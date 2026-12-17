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

// CHARS 只收 GB2312 汉字，全部位于基本 CJK 区。曲库搜索会逐字调用这些
// 查询；HashMap 的哈希与随机查找在 MIPS 单核上是提交搜索时数百毫秒的主因。
// 用 Unicode 区间直接索引，未知字返回 None；表只在第一次使用时构建一次。
const CJK_BASE: u32 = 0x4E00;
const CJK_COUNT: usize = 0xA000 - CJK_BASE as usize; // 0x4E00..=0x9FFF

fn cjk_index(c: char) -> Option<usize> {
    let n = c as u32;
    if (CJK_BASE..0xA000).contains(&n) {
        Some((n - CJK_BASE) as usize)
    } else {
        None
    }
}

/// 汉字首字母位图：bit0 = 'a'。多音字把每个读音的首字母都置位，
/// 这样「棋」既能用 ji 也能用 qi 命中。
pub fn initial_mask(c: char) -> Option<u32> {
    let i = cjk_index(c)?;
    let bits = mask_table()[i];
    (bits != 0).then_some(bits)
}

fn mask_table() -> &'static [u32; CJK_COUNT] {
    static MAP: OnceLock<&'static [u32; CJK_COUNT]> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = Box::new([0u32; CJK_COUNT]);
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
                if let Some(i) = cjk_index(ch) {
                    m[i] |= bit;
                }
            }
        }
        Box::leak(m)
    })
}

/// 汉字 → 拼音音节（不带声调）。多音字取单字表里第一次出现的那条。
/// 供曲库搜索的全拼匹配使用。
pub fn syllable(c: char) -> Option<&'static str> {
    let i = cjk_index(c)?;
    let py = syllable_table()[i];
    (!py.is_empty()).then_some(py)
}

/// 汉字音节表：由单字表反查构建，只建一次；首次出现的读音优先。
fn syllable_table() -> &'static [&'static str; CJK_COUNT] {
    static MAP: OnceLock<&'static [&str; CJK_COUNT]> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = Box::new([""; CJK_COUNT]);
        for (py, chars) in CHARS.iter() {
            for ch in chars.chars() {
                if let Some(i) = cjk_index(ch) {
                    if m[i].is_empty() {
                        m[i] = *py;
                    }
                }
            }
        }
        Box::leak(m)
    })
}

/// 汉字 → 拼音首字母（大写）。ASCII 字母转大写，数字与符号归到 '#'。
/// 供曲库的字母索引与排序使用。
pub fn initial(c: char) -> char {
    if c.is_ascii_alphabetic() {
        return c.to_ascii_uppercase();
    }
    syllable(c)
        .and_then(|py| py.as_bytes().first())
        .map(|b| (*b as char).to_ascii_uppercase())
        .unwrap_or('#')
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
    artist: bool,
}

type WordJob = Box<dyn FnOnce() -> Vec<(String, bool)> + Send>;

#[derive(Default)]
struct UserIndex {
    pending: Option<WordJob>,
    building: bool,
    snapshot: std::sync::Arc<Vec<UserWord>>,
}

static USER: OnceLock<Mutex<UserIndex>> = OnceLock::new();

fn build_words(items: Vec<(String, bool)>) -> Vec<UserWord> {
    let idx = index();
    let mut v = Vec::new();
    let mut add = |word: &str, artist: bool| {
        let mut full = String::new();
        let mut init = String::new();
        for ch in word.chars() {
            let Some(syl) = idx.chars.get(&ch) else { return; };
            full.push_str(syl);
            init.push_str(&syl[..1]);
        }
        if !full.is_empty() {
            v.push(UserWord { full, init, word: word.to_owned(), artist });
        }
    };
    for (s, artist) in items {
        if artist && !s.chars().all(|ch| idx.chars.contains_key(&ch)) {
            // Mixed-script artist labels often have a Latin prefix. Keep each
            // actual Han name, never join two names across punctuation.
            for token in s.split(|ch| !idx.chars.contains_key(&ch)) {
                if token.chars().count() >= 2 { add(token, true); }
            }
        } else {
            add(&s, artist);
        }
    }
    v.sort_unstable_by(|a,b| a.full.cmp(&b.full).then(a.word.cmp(&b.word)).then(b.artist.cmp(&a.artist)));
    v.dedup_by(|a,b| a.word == b.word);
    v
}

/// Keep one running job and only the latest pending library snapshot. The UI
/// never holds this mutex while parsing, sorting, searching or freeing words.
pub(crate) fn replace_user_words(build: impl FnOnce() -> Vec<(String, bool)> + Send + 'static) {
    let index = USER.get_or_init(|| Mutex::new(UserIndex::default()));
    enqueue_words(index, Box::new(build));
}

fn enqueue_words(index: &'static Mutex<UserIndex>, build: WordJob) {
    let mut state = index.lock().unwrap_or_else(|e| e.into_inner());
    let old = state.pending.replace(build);
    let running = state.building;
    state.building = true;
    drop(state);
    drop(old);
    if running { return; }
    let spawned = std::thread::Builder::new().name("r3-words".into()).spawn(move || {
        unsafe { let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15); }
        loop {
            let job = index.lock().unwrap_or_else(|e| e.into_inner()).pending.take();
            let Some(job) = job else { return; };
            let measure = crate::shell::telemetry::start();
            let words = std::sync::Arc::new(build_words(job()));
            crate::shell::telemetry::finish(measure, "worker", "pinyin", 0, words.len(), 0, true);
            let mut state = index.lock().unwrap_or_else(|e| e.into_inner());
            if state.pending.is_none() {
                let old = std::mem::replace(&mut state.snapshot, words);
                state.building = false;
                drop(state);
                drop(old);
                return;
            }
            // A newer library arrived. Discard this result before publication.
        }
    });
    if let Err(err) = spawned {
        let old = std::mem::take(&mut *index.lock().unwrap_or_else(|e| e.into_inner()));
        drop(old);
        eprintln!("pinyin worker unavailable: {err}");
    }
}

fn match_words(words: &[UserWord], comp: &str, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit || words.is_empty() { return; }
    // Check an exact alternate pronunciation without generating the Cartesian
    // product of all pronunciations of a name. CHARS only contains GB2312 Han.
    let sounds = split(comp).map(|syllables| syllables.into_iter()
        .filter_map(chars_for).collect::<Vec<_>>()).unwrap_or_default();
    for u in words {
        if out.len() >= limit { break; }
        let direct = u.full.starts_with(comp) || u.init.starts_with(comp);
        let alternate = u.artist && (
            (sounds.len() >= 2 && u.word.len() == sounds.len()*3
                && u.word.chars().zip(&sounds).all(|(ch,set)| set.contains(ch)))
            || (comp.len() >= 2 && u.word.len() == comp.len()*3
                && u.word.chars().zip(comp.bytes()).all(|(ch,key)| key.is_ascii_lowercase()
                    && initial_mask(ch).is_some_and(|m| m & (1 << (key - b'a')) != 0))));
        if direct || alternate { push_unique(out, &u.word, limit); }
    }
}

fn user_matches(comp: &str, out: &mut Vec<String>, limit: usize) {
    let Some(m) = USER.get() else { return; };
    let state = m.lock().unwrap_or_else(|e| e.into_inner());
    if state.building { return; }
    let words = state.snapshot.clone();
    drop(state);
    match_words(&words, comp, out, limit);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pinyin() {
        let c = candidates("nihao", 10);
        assert!(c.iter().any(|w| w == "你好"), "全拼 nihao 应命中 你好，实际 {:?}", c);
    }

    #[test]
    fn initials() {
        let c = candidates("nh", 10);
        assert!(c.iter().any(|w| w == "你好"), "简拼 nh 应命中 你好，实际 {:?}", c);
    }

    #[test]
    fn auto_segment() {
        let c = candidates("woaini", 10);
        assert!(c.iter().any(|w| w == "我爱你"), "自动分词应命中 我爱你，实际 {:?}", c);
        assert_eq!(auto_separate("nihao"), "ni'hao");
    }

    #[test]
    fn char_tables() {
        // 首字母表存大写，便于和曲库排序键直接比较。
        assert_eq!(initial('邓'), 'D');
        assert_eq!(initial('音'), 'Y');
        assert_eq!(syllable('音'), Some("yin"));
        // 数字与符号统一归到 '#'，保证字母索引只有 A-Z 与 #。
        assert_eq!(initial('7'), '#');
    }

    /// 记录已知限制（OBS-03）：字典里同一个字可能出现在多个音节组，
    /// 首字母取“按音节字母序第一个”的分组，多音字/误收字的索引会偏。
    /// 例如「棋」应为 Q，这里返回 J；搜索用的位掩码同时包含 J/Q，不受影响。
    #[test]
    fn polyphonic_initial_is_known_limitation() {
        assert_eq!(initial('棋'), 'J');
        assert_ne!(initial_mask('棋').unwrap_or(0) & (1u32 << ('Q' as u8 - b'A')), 0);
    }

    #[test]
    fn separators_are_transparent() {
        let a = candidates("nihao", 10);
        let b = candidates("'ni'hao'", 10);
        assert_eq!(a, b, "隔音符不应改变候选结果");
    }

    #[test]
    fn empty_and_limit() {
        assert!(candidates("", 10).is_empty());
        assert!(candidates("zzzzzz", 10).is_empty());
        let c = candidates("a", 3);
        assert!(c.len() <= 3, "limit 必须生效，实际 {}", c.len());
        assert!(candidates("a", 0).is_empty());
    }

    /// 超长输入不能 panic，也不能无限累积候选。
    #[test]
    fn very_long_input() {
        let long = "a".repeat(500);
        let c = candidates(&long, 5);
        assert!(c.len() <= 5);
    }

    /// 直接索引表必须覆盖 CHARS 中每个字，并与旧反查规则一致：
    /// 音节取第一次出现，首字母位图汇总所有读音。
    #[test]
    fn direct_tables_match_dictionary() {
        let mut checked = 0usize;
        for (py, chars) in CHARS.iter() {
            let first = py.chars().next().unwrap();
            let bit = 1u32 << (first.to_ascii_lowercase() as u8 - b'a');
            for ch in chars.chars() {
                assert!(cjk_index(ch).is_some(), "字典字超出 CJK 基本区: {ch}");
                assert!(syllable(ch).is_some(), "字典字缺少音节: {ch}");
                assert_ne!(initial_mask(ch).unwrap() & bit, 0, "{ch} 缺少 {py} 位");
                checked += 1;
            }
        }
        assert!(checked > 6000, "字典覆盖数量异常: {checked}");
        assert_eq!(initial_mask('😀'), None);
        assert_eq!(syllable('A'), None);
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;

    #[test]
    fn mixed_script_artist_allows_alternate_full_and_initial_pronunciations() {
        let words = build_words(vec![
            ("G.E.M.邓紫棋".to_string(), true),
            ("邓紫棋".to_string(), false),
            ("嘉宾 / 其他".to_string(), true),
            ("123".to_string(), false),
        ]);
        assert_eq!(words.len(),3);
        for query in ["dengziqi","dzq","dengziji"] {
            let mut out = Vec::new();
            match_words(&words, query, &mut out, 8);
            assert_eq!(out, vec!["邓紫棋"]);
        }
        assert!(!words.iter().any(|w| w.word=="嘉宾其他"));
    }

    #[test]
    fn work_queue_replaces_the_previous_library_instead_of_accumulating() {
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};
        static TEST_INDEX: OnceLock<Mutex<UserIndex>> = OnceLock::new();
        let index = TEST_INDEX.get_or_init(|| Mutex::new(UserIndex::default()));
        let (started, waiting) = channel();
        let (resume, proceed) = channel();
        let (seen, executed) = channel();
        let timeout = Duration::from_secs(8);
        enqueue_words(index, Box::new(move || {
            started.send(()).unwrap();
            proceed.recv_timeout(timeout).unwrap();
            vec![("张三".into(), true)]
        }));
        waiting.recv_timeout(timeout).unwrap();
        for name in ["李四", "王五"] {
            let seen = seen.clone();
            enqueue_words(index, Box::new(move || {
                seen.send(name).unwrap();
                vec![(name.into(), true)]
            }));
        }
        assert!(index.lock().unwrap().building);
        resume.send(()).unwrap();
        assert_eq!(executed.recv_timeout(timeout).unwrap(), "王五");
        let start = Instant::now();
        loop {
            let state = index.lock().unwrap();
            if !state.building {
                assert!(state.pending.is_none());
                assert_eq!(state.snapshot.len(), 1);
                assert_eq!(state.snapshot[0].word, "王五");
                break;
            }
            assert!(state.snapshot.is_empty(), "stale library published");
            drop(state);
            assert!(start.elapsed() < timeout);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(executed.try_recv().is_err());
    }
}
