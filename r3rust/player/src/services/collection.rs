//! CUE-aware playlist, rating, history and per-song offset persistence.
use std::collections::BTreeMap;
use crate::shell::Track;
pub(crate) type Key = (String, u32);
#[derive(Default, Clone)]
pub struct List {
    pub name: String,
    pub entries: Vec<Key>,
}
pub(crate) fn key(t: &Track) -> Key {
    (t.path.clone(), t.start_ms)
}
#[derive(Default)]
pub(crate) struct Collection {
    pub added: Vec<Key>,
    pub lists: Vec<List>,
    pub ratings:BTreeMap<Key,u8>,
    pub rating_revision:u64,
    pub lyric_steps:BTreeMap<Key,i8>,
    pub plays: BTreeMap<Key, (u32, u64)>,
    serial: u64,
}
impl Collection {
    // r126 rejects an entire lists1 file if it encounters an unknown row.
    // Keep per-track timing separate and avoid re-encoding lists on each tap.
    pub fn encode_offsets(&self)->String {
        use std::fmt::Write;
        let mut text=String::from("lyrics1\n");
        for ((path,start),n) in &self.lyric_steps {
            if !path.contains(['\r','\n','\0']) {
                let _=writeln!(text,"{n}\t{start}\t{path}");
            }
        }
        text
    }
    pub fn load_offsets(&mut self,text:&str)->bool{
        let mut rows=text.lines();
        if rows.next()!=Some("lyrics1"){return false}
        let mut steps=BTreeMap::new();
        for line in rows{
            let mut row=line.splitn(3,'\t');
            let Some(n @ -30..=30)=row.next().and_then(|v|v.parse::<i8>().ok()) else{return false};
            let Some(start)=row.next().and_then(|v|v.parse::<u32>().ok()) else{return false};
            let Some(path)=row.next().filter(|s|!s.is_empty()) else{return false};
            if n!=0 {steps.insert((path.into(),start),n);}
        }
        self.lyric_steps=steps;
        true
    }
    pub fn toggle_rating(&mut self,k:Key,n:u8){
        if !(1..=5).contains(&n){return}
        if self.ratings.get(&k)==Some(&n){self.ratings.remove(&k);}else{self.ratings.insert(k,n);}
        self.rating_revision=self.rating_revision.wrapping_add(1);
    }
    // A scan is one batch. Preserve scan order within it, and keep older
    // batches behind newly discovered songs even if the library is re-sorted.
    pub fn scan_delta(&mut self, prev: &[Track], next: &[Track]) -> bool {
        if next.is_empty() {
            return false;
        }
        let known = prev
            .iter()
            .map(|t| (t.path.as_str(), t.start_ms))
            .collect::<std::collections::BTreeSet<_>>();
        let mut added = next
            .iter()
            .filter(|t| !known.contains(&(t.path.as_str(), t.start_ms)))
            .take(200)
            .map(key)
            .collect::<Vec<_>>();
        if added.is_empty() {
            return false;
        }
        let batch = added
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        added.extend(
            self.added
                .iter()
                .filter(|k| !batch.contains(k))
                .take(200 - added.len())
                .cloned(),
        );
        if added == self.added {
            return false;
        }
        self.added = added;
        true
    }
    pub fn record(&mut self, t: &Track) {
        self.serial = self.serial.saturating_add(1);
        let e = self.plays.entry(key(t)).or_default();
        e.0 = e.0.saturating_add(1);
        e.1 = self.serial;
    }
    pub fn encode(&self) -> String {
        use std::fmt::Write;
        let mut out = "lists1\n".to_string();
        for (path, start) in &self.added {
            if !path.contains(['\r', '\n']) {
                let _ = writeln!(out, "A\t{start}\t{path}");
            }
        }
        for ((path, start), (n, last)) in &self.plays {
            if !path.contains(['\r', '\n']) {
                let _ = writeln!(out, "P\t{n}\t{last}\t{start}\t{path}");
            }
        }
        for ((path,start),n) in &self.ratings {
            if !path.contains(['\r','\n']) {let _=writeln!(out,"R\t{n}\t{start}\t{path}");}
        }
        for l in &self.lists {
            let _ = writeln!(out, "L\t{}", l.name);
            for (path, start) in &l.entries {
                if !path.contains(['\r', '\n']) {
                    let _ = writeln!(out, "T\t{start}\t{path}");
                }
            }
        }
        out
    }
    pub fn decode(s: &str) -> Option<Self> {
        let mut it = s.lines();
        if it.next() != Some("lists1") {
            return None;
        }
        let mut a = Self::default();
        for line in it {
            let (kind, rest) = line.split_once('\t')?;
            match kind {
                "L" if !rest.is_empty() => a.lists.push(List {
                    name: rest.into(),
                    entries: vec![],
                }),
                "A" => {
                    let (start, path) = rest.split_once('\t')?;
                    if a.added.len() < 200 {
                        a.added.push((path.into(), start.parse().ok()?));
                    }
                }
                "T" => {
                    let (start, path) = rest.split_once('\t')?;
                    a.lists
                        .last_mut()?
                        .entries
                        .push((path.into(), start.parse().ok()?));
                }
                "R" => {
                    let mut fields=rest.splitn(3,'\t');
                    let rating:u8=fields.next()?.parse().ok()?;
                    let start=fields.next()?.parse().ok()?;
                    if (1..=5).contains(&rating){a.ratings.insert((fields.next()?.into(),start),rating);}
                }
                "P" => {
                    let mut r = rest.splitn(4, '\t');
                    let n = r.next()?.parse().ok()?;
                    let last = r.next()?.parse().ok()?;
                    let start = r.next()?.parse().ok()?;
                    let path = r.next()?;
                    a.serial = a.serial.max(last);
                    a.plays.insert((path.into(), start), (n, last));
                }
                _ => return None,
            }
        }
        Some(a)
    }
}
