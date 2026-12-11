#!/usr/bin/env python3
"""生成 player/src/shell/input/dict.rs（拼音单字表 + 常用词表）。

数据来源（均为公开数据，下载后放到同一个目录）：

  pinyin.txt  https://raw.githubusercontent.com/mozillazg/pinyin-data/master/pinyin.txt
              形如 `U+4E00: yī  # 一`，给出每个汉字的读音。
  phrase.txt  https://raw.githubusercontent.com/mozillazg/phrase-pinyin-data/master/pinyin.txt
              形如 `一不小心: yí bù xiǎo xīn`，给出词组的正确读音（解决多音字）。
  jieba.txt   https://raw.githubusercontent.com/fxsjy/jieba/master/jieba/dict.txt
              形如 `我们 1234 r`，给出词频，用来挑常用词和给单字排序。

用法：
  python gen_pinyin.py <数据目录> [输出文件]

只依赖标准库；生成的 Rust 文件随 crate 编译，设备上运行时不需要解析。
"""

import os
import sys
import unicodedata

# 声调符号去掉后 ü 会退化成 u，按输入习惯还原成 v（绿 = lv）。
UMLAUT = "üǖǘǚǜ"

MAX_WORDS = 8000
MAX_WORD_LEN = 4
MIN_WORD_FREQ = 40


def is_han(ch):
    o = ord(ch)
    return 0x3400 <= o <= 0x9FFF or 0xF900 <= o <= 0xFAFF


def to_ascii(syl):
    out = []
    for ch in syl:
        if ch in UMLAUT:
            out.append("v")
            continue
        d = unicodedata.normalize("NFD", ch)
        base = "".join(c for c in d if not unicodedata.combining(c))
        out.append(base)
    s = "".join(out).lower()
    return "".join(c for c in s if "a" <= c <= "z")


def read_chars(path):
    """汉字 -> 全部读音（去声调、去重、保留原始顺序，第一个即主读音）。"""
    chars = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or ":" not in line:
                continue
            if "# " not in line:
                continue
            ch = line.split("#", 1)[1].strip()
            if len(ch) != 1 or not is_han(ch):
                continue
            rest = line.split(":", 1)[1].split("#")[0].strip()
            syls = [to_ascii(s) for s in rest.split(",")]
            syls = [s for s in syls if s]
            if syls:
                chars[ch] = list(dict.fromkeys(syls))
    return chars


def read_phrases(path):
    phrases = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or ": " not in line:
                continue
            word, py = line.split(": ", 1)
            syls = [to_ascii(s) for s in py.split()]
            if not syls or any(not s for s in syls):
                continue
            if len(word) != len(syls) or not all(is_han(c) for c in word):
                continue
            phrases[word] = "".join(syls)
    return phrases


def read_freq(path):
    freq = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            parts = line.split()
            if len(parts) < 2:
                continue
            try:
                n = int(parts[1])
            except ValueError:
                continue
            freq[parts[0]] = n
    return freq


def gb2312_ok(ch):
    try:
        ch.encode("gb2312")
        return True
    except UnicodeEncodeError:
        return False


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    data = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(
        os.path.dirname(os.path.abspath(__file__)),
        "..", "player", "src", "shell", "input", "dict.rs")

    chars = read_chars(os.path.join(data, "pinyin.txt"))
    phrases = read_phrases(os.path.join(data, "phrase.txt"))
    freq = read_freq(os.path.join(data, "jieba.txt"))

    # ---- 单字：只要 GB2312 里的常用字（6763 个），按常用度排序 ----
    common = [c for c in chars if gb2312_ok(c)]
    common.sort(key=lambda c: (-freq.get(c, 0), c))
    by_syl = {}
    for c in common:
        # 多音字在每个读音下都出现，否则输入 hang 就找不到「行」。
        for syl in chars[c]:
            by_syl.setdefault(syl, []).append(c)
    # 只有一个读音的字，才能安全地用它拼出词组读音。
    single = {c: chars[c][0] for c in chars if len(chars[c]) == 1}

    # ---- 词：jieba 词频挑常用词，读音优先取词组表 ----
    words = []
    for w, n in freq.items():
        if not (2 <= len(w) <= MAX_WORD_LEN) or n < MIN_WORD_FREQ:
            continue
        if not all(is_han(c) for c in w):
            continue
        py = phrases.get(w)
        if py is None:
            # 没有词组读音时只拼单音字，避免把「银行」拼成 yinxing。
            if not all(c in single for c in w):
                continue
            py = "".join(single[c] for c in w)
        words.append((py, w, n))
    words.sort(key=lambda t: -t[2])
    words = words[:MAX_WORDS]
    words.sort(key=lambda t: (t[0], -t[2], t[1]))
    # 同一个词在 dict 里可能出现两次（词频表本身有重复），去掉重复的（拼音,词）。
    seen = set()
    uniq = []
    for py, w, _ in words:
        if (py, w) in seen:
            continue
        seen.add((py, w))
        uniq.append((py, w))

    lines = []
    lines.append("//! 拼音字词表。由 `r3rust/tools/gen_pinyin.py` 生成，不要手改。\n")
    lines.append("//!\n")
    lines.append("//! `CHARS` 按音节分组，组内按常用度降序；`WORDS` 按全拼升序，\n")
    lines.append("//! 同拼音按常用度降序，方便用二分查找做前缀匹配。\n")
    lines.append("\n/// 单字表：`(音节, 同音字)`，同音字按常用度排列。\n")
    lines.append("pub(super) static CHARS: &[(&str, &str)] = &[\n")
    for syl in sorted(by_syl):
        lines.append('    ("%s", "%s"),\n' % (syl, "".join(by_syl[syl])))
    lines.append("];\n")
    lines.append("\n/// 词表：`(全拼, 词)`，按全拼升序。\n")
    lines.append("pub(super) static WORDS: &[(&str, &str)] = &[\n")
    for py, w in uniq:
        lines.append('    ("%s", "%s"),\n' % (py, w))
    lines.append("];\n")

    text = "".join(lines)
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print("chars=%d syllables=%d words=%d bytes=%d -> %s"
          % (len(common), len(by_syl), len(uniq), len(text.encode("utf-8")), out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
