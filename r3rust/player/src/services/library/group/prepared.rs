//! Persistent candidate masks and stable title order. Never use a positive
//! mask result as a match. The same literal, CUE and pinyin tests still run.
use super::*;

pub(crate) struct Prepared {
    masks: Vec<u32>,
    pairs: Vec<LetterPairs>,
    order: Vec<usize>,
    letters: Vec<u8>,
}

impl Prepared {
    pub(crate) fn build(tracks: &[Track], pause: impl Fn() -> bool) -> Option<Self> {
        if tracks.len() > ViewCache::LIMIT {
            return None;
        }
        let mut masks = Vec::with_capacity(tracks.len());
        let mut pairs = Vec::with_capacity(tracks.len());
        for (i, track) in tracks.iter().enumerate() {
            if i % 32 == 0 && !pause() {
                return None;
            }
            let mut p = LetterPairs::default();
            masks.push(letter_mask(track, Some(&mut p)));
            pairs.push(p);
        }
        if !pause() {
            return None;
        }
        let (order, sections) = compute_song_view(tracks, "", None, 1, None)?;
        let mut letters = vec![b'#'; tracks.len()];
        for (i, (key, start)) in sections.iter().enumerate() {
            let end = sections.get(i + 1).map_or(order.len(), |s| s.1);
            letters[*start..end].fill(*key as u8);
        }
        Some(Self {
            masks,
            pairs,
            order,
            letters,
        })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.order.len() * 39);
        for i in 0..self.order.len() {
            bytes.extend(self.masks[i].to_le_bytes());
            for part in self.pairs[i].0 {
                bytes.extend(part.to_le_bytes());
            }
            bytes.extend((self.order[i] as u16).to_le_bytes());
            bytes.push(self.letters[i]);
        }
        bytes
    }

    pub(crate) fn decode(data: &[u8], n: usize) -> Option<Self> {
        if n > ViewCache::LIMIT || data.len() != n * 39 {
            return None;
        }
        let mut seen = vec![false; n];
        let mut masks = Vec::with_capacity(n);
        let mut pairs = Vec::with_capacity(n);
        let mut order = Vec::with_capacity(n);
        let mut letters = Vec::with_capacity(n);
        for row in data.chunks_exact(39) {
            masks.push(u32::from_le_bytes(row[..4].try_into().ok()?));
            let mut p = LetterPairs::default();
            for (slot, part) in p.0.iter_mut().zip(row[4..36].chunks_exact(4)) {
                *slot = u32::from_le_bytes(part.try_into().ok()?);
            }
            pairs.push(p);
            let id = u16::from_le_bytes([row[36], row[37]]) as usize;
            if std::mem::replace(seen.get_mut(id)?, true)
                || !(row[38] == b'#' || row[38].is_ascii_uppercase())
            {
                return None;
            }
            order.push(id);
            letters.push(row[38]);
        }
        Some(Self {
            masks,
            pairs,
            order,
            letters,
        })
    }

    pub(crate) fn run(
        &self,
        tracks: &[Track],
        id: &SongViewId,
        cancel: &ViewCancel,
    ) -> Option<(Vec<usize>, Vec<(char, usize)>, bool)> {
        let generation = ViewCancel::key(id.generation);
        if cancel.cancelled(generation) || tracks.len() != self.order.len() {
            return None;
        }
        if id.scope.is_some() || id.sort != 1 {
            let (v, s) = compute_filtered(
                tracks,
                &id.query,
                id.scope.as_ref(),
                id.sort,
                Some((cancel, id.generation)),
                &self.masks,
                &self.pairs,
            )?;
            return Some((v, s, false));
        }
        let q = id.query.trim().to_lowercase();
        let matcher = Match::new(&q, tracks.len(), &self.masks, &self.pairs);
        let mut list = Vec::with_capacity(if q.is_empty() { tracks.len() } else { 64 });
        let mut sections = Vec::new();
        let mut previous = 0;
        for (pos, &idx) in self.order.iter().enumerate() {
            if pos & 255 == 0 && cancel.cancelled(generation) {
                return None;
            }
            if !q.is_empty() && (!matcher.possible(idx) || !matcher.hit(&tracks[idx])) {
                continue;
            }
            let key = self.letters[pos];
            if previous != key {
                sections.push((key as char, list.len()));
                previous = key;
            }
            list.push(idx);
        }
        Some((list, sections, q.is_empty()))
    }
}

#[cfg(test)]
#[test]
fn sqlite_order_and_masks_match_normal_queries() {
    let tracks: Vec<_> = [
        "/a/邓紫棋 - 泡沫.flac",
        "/a/邓紫棋 - 下个路口.flac",
        "/b/K-İ.MP3",
        "/b/周杰伦 - 七里香.wav",
        "/b/乐 - 七里香.ogg",
        "/b/One_A./Test.mp3",
    ]
    .map(Track::from_path)
    .into();
    let cancel = ViewCancel::new();
    cancel.restart(8);
    let mut b = Prepared::build(&tracks, || true).unwrap().encode();
    let index = Prepared::decode(&b, tracks.len()).unwrap();
    for sort in 0..=3 {
        for query in [
            "",
            " ",
            "d",
            "DZQ",
            "dzj",
            "deng",
            "周",
            "k",
            "i",
            "359",
            "七里香",
            "flac",
            "mp3",
            "abc",
        ] {
            let id = SongViewId {
                generation: 8,
                revision: 1,
                scope: None,
                sort,
                query: query.into(),
            };
            let (actual, sections, _) = index.run(&tracks, &id, &cancel).unwrap();
            assert_eq!(
                (actual, sections),
                compute_song_view(&tracks, query, None, sort, None).unwrap()
            );
        }
    }
    b[36] = 255;
    assert!(Prepared::decode(&b, tracks.len()).is_none());
    assert!(Prepared::decode(&[], tracks.len()).is_none());
}

#[cfg(test)]
#[test]
fn ascii_filter_preserves_lowercase_and_overlapping_hits() {
    for text in [
        "",
        "AbAbABA",
        "中文ABC",
        "耀Kİ",
        "KELVIN",
        "前缀–suffix",
        "A.İB",
    ] {
        let lower = text
            .chars()
            .flat_map(char::to_lowercase)
            .collect::<String>();
        for needle in [
            "", "ababa", "abc", "k", "ki", "kelvin", "i", "ib", "suffix", "前缀", "A.",
        ] {
            assert_eq!(
                TextQuery::new(needle).contains(text),
                lower.contains(&needle.to_lowercase())
            );
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "uses a private LYRA_USER_FIXTURE snapshot when available"]
fn device_query_order_matches_unfiltered_search() {
    let Some(dir) = std::env::var_os("LYRA_USER_FIXTURE") else {
        return;
    };
    let file = std::path::Path::new(&dir).join("lyra/shared/music/library.txt");
    if !file.is_file() {
        return;
    }
    let raw = std::fs::read_to_string(file).unwrap();
    let tracks = crate::services::library::parse_cached(
        crate::services::library::MUSIC_ROOT,
        &raw,
        std::time::Instant::now(),
    );
    assert!(!tracks.is_empty());
    if tracks.len() > ViewCache::LIMIT {
        return;
    }
    let data = Prepared::build(&tracks, || true).unwrap().encode();
    let index = Prepared::decode(&data, tracks.len()).unwrap();
    let cancel = ViewCancel::new();
    cancel.restart(1);
    for query in [
        "", "d", "DZQ", "dz", "qi", "xin", "ZJL", "chong", "359", "flac", "光", "爱", "love",
        "live", "123", "cafe", "abc", "华",
    ] {
        let id = SongViewId {
            generation: 1,
            revision: 1,
            scope: None,
            sort: 1,
            query: query.into(),
        };
        let (actual, sections, _) = index.run(&tracks, &id, &cancel).unwrap();
        let expected = compute_song_view(&tracks, query, None, 1, None).unwrap();
        assert!(
            (actual, sections) == expected,
            "query results diverged for {query}"
        );
    }
}
