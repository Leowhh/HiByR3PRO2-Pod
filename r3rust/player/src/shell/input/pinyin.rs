//! 全拼 / 简拼 / 自动分词三种输入方式的核心。
//!
//! 词表按全拼升序排列，「拼音以输入串开头」的条目在数组里必然是连续的一段，
//! 所以一次二分找到起点、顺序扫过去就够，不需要额外建索引。
//!
//! 简拼（`nh` → 你好）和自动分词（`woaini` → 我爱你）都需要知道音节边界，
//! 用单字表 `CHARS` 的音节全集做回溯切分。6000 多条词的首字母索引由
//! `warm_up()` 在后台线程里建好，避免第一次按键时在 UI 线程里卡一下。

use super::dict::{CHARS, WORDS};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// `comp` 本身就是一个完整音节时，返回它的同音字（按常用度排列）。
fn chars_for(comp: &str) -> Option<&'static str> {
    CHARS
        .binary_search_by(|(s, _)| (*s).cmp(comp))
        .ok()
        .map(|i| CHARS[i].1)
}

fn push_unique(out: &mut Vec<String>, s: &str, limit: usize) {
    if out.len() >= limit {
        return;
    }
    if out.iter().any(|v| v == s) {
        return;
    }
    out.push(s.to_string());
}

/// 把一串全拼切成音节（回溯，优先长音节）。切不动返回 `None`。
fn split(comp: &str) -> Option<Vec<&'static str>> {
    fn rec(s: &str, out: &mut Vec<&'static str>) -> bool {
        if s.is_empty() {
            return true;
        }
        let max = s.len().min(6);
        for n in (1..=max).rev() {
            if !s.is_char_boundary(n) {
                continue;
            }
            let head = &s[..n];
            if let Ok(i) = CHARS.binary_search_by(|(p, _)| (*p).cmp(head)) {
                out.push(CHARS[i].0);
                if rec(&s[n..], out) {
                    return true;
                }
                out.pop();
            }
        }
        false
    }
    let mut out = Vec::new();
    if rec(comp, &mut out) && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// 汉字首字母位图：bit0 = 'a'。多音字把每个读音的首字母都置位，
/// 这样「棋」既能用 ji 也能用 qi 命中。
pub fn initial_mask(c: char) -> Option<u32> {
    mask_map().get(&c).copied()
}

fn mask_map() -> &'static HashMap<char, u32> {
    static MAP: OnceLock<HashMap<char, u32>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<char, u32> = HashMap::with_capacity(24_000);
        for (py, chars) in CHARS.iter() {
            let Some(c0) = py.chars().next() else {
                continue;
            };
            let c0 = c0.to_ascii_lowercase();
            if !c0.is_ascii_lowercase() {
                continue;
            }
            let bit = 1u32 << (c0 as u8 - b'a');
            for ch in chars.chars() {
                *m.entry(ch).or_insert(0) |= bit;
            }
        }
        m
    })
}

/// 汉字 → 拼音音节（不带声调）。多音字取单字表里第一次出现的那条。
/// 供曲库搜索的全拼匹配使用。
pub fn syllable(c: char) -> Option<&'static str> {
    syllable_map().get(&c).copied()
}

/// 汉字音节表：由单字表反查构建，只建一次。
fn syllable_map() -> &'static HashMap<char, &'static str> {
    static MAP: OnceLock<HashMap<char, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<char, &'static str> = HashMap::with_capacity(24_000);
        for (py, chars) in CHARS.iter() {
            for ch in chars.chars() {
                m.entry(ch).or_insert(*py);
            }
        }
        m
    })
}

/// 汉字 → 拼音首字母（大写）。ASCII 字母转大写，数字与符号归到 '#'。
/// 供曲库的字母索引与排序使用。
pub fn initial(c: char) -> char {
    if c.is_ascii_alphabetic() {
        return c.to_ascii_uppercase();
    }
    let map = initial_map();
    *map.get(&c).unwrap_or(&'#')
}

/// 汉字首字母表：由单字表反查构建，只建一次。
fn initial_map() -> &'static HashMap<char, char> {
    static MAP: OnceLock<HashMap<char, char>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<char, char> = HashMap::with_capacity(24_000);
        for (py, chars) in CHARS.iter() {
            let up = py.chars().next().unwrap_or('#').to_ascii_uppercase();
            for ch in chars.chars() {
                m.entry(ch).or_insert(up);
            }
        }
        m
    })
}

/// 音节串 → 首字母串（简拼）。
fn initials_of(comp: &str) -> Option<String> {    let syls = split(comp)?;
    let mut s = String::with_capacity(syls.len());
    for y in &syls {
        s.push_str(&y[..1]);
    }
    Some(s)
}

/// 自动分词：`woaini` → 我 + 爱 + 你。
fn segmented(comp: &str) -> Option<String> {
    let syls = split(comp)?;
    if syls.len() < 2 {
        return None;
    }
    let mut out = String::with_capacity(syls.len());
    for y in syls {
        out.push(chars_for(y)?.chars().next()?);
    }
    Some(out)
}

/// `s` 是某个音节的半截（如刚敲的 `sh`），还可能继续长成 `sha` / `shan`。
fn is_syl_prefix(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    match CHARS.binary_search_by(|(p, _)| (*p).cmp(s)) {
        Ok(_) => true,
        Err(i) => i < CHARS.len() && CHARS[i].0.starts_with(s),
    }
}

/// 从前往后贪心切音节，给输入框里的拼音串自动加隔音符：
/// `nihao` → `ni'hao`。整段都凑不成音节时按简拼逐字母分隔，
/// `zjl` → `z'j'l`；末尾还没输完的散字母原样保留。
fn greedy_separate(comp: &str) -> String {
    let mut out = String::new();
    let mut rest = comp;
    while !rest.is_empty() {
        let max = rest.len().min(6);
        let mut n = 0;
        for k in (1..=max).rev() {
            if !rest.is_char_boundary(k) {
                continue;
            }
            if chars_for(&rest[..k]).is_some() {
                n = k;
                break;
            }
        }
        if n == 0 {
            // 剩下的部分是某个音节的半截（刚敲到 `sh`），先原样留着，
            // 等下一个键再切；完全凑不成音节才按简拼逐字母分隔。
            if is_syl_prefix(rest) {
                if !out.is_empty() {
                    out.push('\'');
                }
                out.push_str(rest);
                break;
            }
            let mut sep = !out.is_empty();
            for ch in rest.chars() {
                if sep {
                    out.push('\'');
                }
                out.push(ch);
                sep = true;
            }
            break;
        }
        if !out.is_empty() {
            out.push('\'');
        }
        out.push_str(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

/// 给拼音串自动标注音节边界：`nihao` → `ni'hao`，`shanhuhai` → `shan'hu'hai`。
///
/// 每次按键都从纯字母串重算，不能沿用上一次已经插好的隔音符：否则早期
/// 敲到 `sh` 时切出来的 `s'h` 会被后面的 `a`、`n` 固化，长成
/// `s'han'hu'hai`。中文模式下 `'` 只可能来自这里，去掉不会有副作用。
pub fn auto_separate(comp: &str) -> String {
    let raw: String = comp.chars().filter(|c| *c != '\'').collect();
    greedy_separate(&raw)
}

struct Index {
    /// (首字母串, 词)，按首字母串升序。
    shorts: Vec<(String, &'static str)>,
    /// 汉字 → 常用读音。
    chars: HashMap<char, &'static str>,
}

fn index() -> &'static Index {
    static IDX: OnceLock<Index> = OnceLock::new();
    IDX.get_or_init(|| {
        let mut shorts = Vec::with_capacity(WORDS.len());
        for &(p, w) in WORDS.iter() {
            let Some(init) = initials_of(p) else { continue };
            if init.len() >= 2 {
                shorts.push((init, w));
            }
        }
        shorts.sort();
        shorts.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        let mut chars = HashMap::new();
        for &(syl, cs) in CHARS.iter() {
            for ch in cs.chars() {
                chars.entry(ch).or_insert(syl);
            }
        }
        Index { shorts, chars }
    })
}

/// 后台预热：把简拼索引和字表建好。
pub fn warm_up() {
    let _ = index();
}

struct UserWord {
    full: String,
    init: String,
    word: String,
}

static USER: OnceLock<Mutex<Vec<UserWord>>> = OnceLock::new();

/// 注册用户词条：`items` 是 (汉字, 上屏文字)，例如 ("周杰伦", "周杰伦")。
/// 汉字逐个用常用读音拼成全拼，同时预计算简拼，搜索时两种打法都能命中。
pub fn add_user_words(items: Vec<(String, String)>) {
    let idx = index();
    let m = USER.get_or_init(|| Mutex::new(Vec::new()));
    let Ok(mut v) = m.lock() else { return };
    for (cn, word) in items {
        let mut full = String::new();
        let mut ok = true;
        for ch in cn.chars() {
            match idx.chars.get(&ch) {
                Some(syl) => full.push_str(syl),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || full.is_empty() {
            continue;
        }
        let init = initials_of(&full).unwrap_or_default();
        v.push(UserWord { full, init, word });
    }
    v.sort_by(|a, b| a.full.cmp(&b.full));
    v.dedup_by(|a, b| a.word == b.word);
}

fn user_matches(comp: &str, out: &mut Vec<String>, limit: usize) {
    let Some(m) = USER.get() else { return };
    let Ok(v) = m.lock() else { return };
    for u in v.iter() {
        if out.len() >= limit {
            break;
        }
        if u.full.starts_with(comp) || (!u.init.is_empty() && u.init.starts_with(comp)) {
            push_unique(out, &u.word, limit);
        }
    }
}

/// 计算候选。顺序：
/// 全拼精确词 → 同音字 → 更长的全拼词 → 用户词（歌手/专辑）→ 简拼 → 自动分词。
///
/// 同音字排在长词前面是刻意的：输入 `wo` 想打的通常是「我」，而不是
/// 「我们」这类更长的词；反过来输入 `women` 时长词又会自动排到前面。
pub fn candidates(raw: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    if raw.is_empty() || limit == 0 {
        return out;
    }
    // `'` 是自动标注的隔音符，匹配词表时先去掉，分词交给 `segmented` 回溯。
    let clean: String = raw.chars().filter(|c| *c != '\'').collect();
    let comp = clean.as_str();
    if comp.is_empty() {
        return out;
    }
    let start = WORDS.partition_point(|(p, _)| *p < comp);
    let mut longer: Vec<(usize, usize)> = Vec::new();
    for i in start..WORDS.len() {
        let (p, w) = WORDS[i];
        if !p.starts_with(comp) {
            break;
        }
        if p.len() == comp.len() {
            push_unique(&mut out, w, limit);
        } else if longer.len() < 96 {
            longer.push((p.len(), i));
        }
    }
    if let Some(cs) = chars_for(comp) {
        for ch in cs.chars() {
            let mut buf = [0u8; 4];
            push_unique(&mut out, ch.encode_utf8(&mut buf), limit);
        }
    }
    // 拼音短的优先：`nihao` 想打的是「你好」，而不是「你好吗」这类更长的词。
    longer.sort();
    for (_, i) in longer {
        push_unique(&mut out, WORDS[i].1, limit);
    }
    user_matches(comp, &mut out, limit);
    let idx = index();
    let at = idx.shorts.partition_point(|(k, _)| k.as_str() < comp);
    for (k, w) in idx.shorts[at..].iter() {
        if !k.starts_with(comp) {
            break;
        }
        push_unique(&mut out, w, limit);
    }
    if let Some(w) = segmented(comp) {
        push_unique(&mut out, &w, limit);
    }
    out
}
