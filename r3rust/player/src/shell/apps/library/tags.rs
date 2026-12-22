//! The window borrows the catalog's immutable groups. Polling never takes a
//! database lock and closing the window does not cancel the shared index.
use super::Shell;
use crate::services::library::database::{self, Facets, Groups};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};
pub(super) const FACETS: [&str; 5] = ["音乐流派", "年代与年份", "作曲家", "高解析度", "音频格式"];

#[derive(Default)]
pub(super) struct Index {
    pub data: Option<Arc<Facets>>,
    formats: Groups,
    pub failed: bool,
    source: Weak<database::Index>,
    waiting: bool,
}
impl Index {
    pub fn start(&mut self, h: &Shell, k: usize) {
        let index = &h.catalog.index;
        let source = Arc::downgrade(index);
        if !self.source.ptr_eq(&source) {
            *self = Self {
                source,
                ..Self::default()
            };
        }
        if let Some(groups) = index.facets.get() {
            self.data = Some(groups.clone());
            self.waiting = false;
            self.failed = false;
            self.formats = Vec::new();
            return;
        }
        if k == 4 {
            // Before the first scan finishes, formats need no tag I/O.
            if self.formats.is_empty() {
                let mut formats = BTreeMap::<String, Vec<usize>>::new();
                for (i, t) in h.tracks.iter().enumerate() {
                    let key = if t.ext.is_empty() {
                        "未知格式".into()
                    } else {
                        t.ext.to_ascii_uppercase()
                    };
                    formats.entry(key).or_default().push(i);
                }
                self.formats = formats.into_iter().collect();
            }
            return;
        }
        if self.waiting {
            return;
        }
        self.failed = !h.device.card_ok && h.library_root.is_some() && !h.scanning;
        if !self.failed {
            // The runtime handles persistence once the card is validated.
            // Standalone previews and custom roots use a memory-only index.
            if !h.scanning
                || h.library_root.as_deref() != Some(crate::services::library::MUSIC_ROOT)
            {
                index.start(&h.tracks, None, Default::default());
            }
            self.waiting = true;
        }
    }
    pub fn stale(&self, h: &Shell) -> bool {
        !self.source.ptr_eq(&Arc::downgrade(&h.catalog.index))
    }
    pub fn pending(&self) -> bool {
        self.waiting
    }
    pub fn poll(&mut self) -> bool {
        if !self.waiting {
            return false;
        }
        if let Some(index) = self.source.upgrade() {
            self.data = index.facets.get().cloned();
            if self.data.is_none() && !index.failed() {
                return false;
            }
        }
        self.failed = self.data.is_none();
        self.waiting = false;
        true
    }
    pub fn get(&self, k: usize) -> &[(String, Vec<usize>)] {
        if let Some(data) = &self.data {
            &data[k]
        } else if k == 4 {
            &self.formats
        } else {
            &[]
        }
    }
}
#[cfg(test)]
mod tests {
    use crate::metadata::Tags;
    use std::fs::File;
    #[test]
    fn hires_matches_the_prototype_boundary() {
        let mut t = Tags {
            bits: 24,
            rate: 88200,
            ..Tags::default()
        };
        assert!(t.high_resolution("flac").is_some());
        t.rate = 48000;
        assert!(t.high_resolution("WAV").is_none());
        t.rate = 192000;
        t.bits = 16;
        assert!(t.high_resolution("FLAC").is_none());
        assert!(t.high_resolution("dsf").is_some());
    }
    #[test]
    fn flac_tags_are_bounded_and_use_real_streaminfo() {
        let mut data = b"fLaC\0\0\0\x22".to_vec();
        let mut stream = [0u8; 34];
        stream[10..14].copy_from_slice(&((96000u32 << 12) | (23 << 4)).to_be_bytes());
        data.extend(stream);
        let mut c = vec![0; 4];
        c.extend(3u32.to_le_bytes());
        for v in ["Genre=Jazz", "DATE=2002-04-01", "COMPOSER=陈"] {
            c.extend((v.len() as u32).to_le_bytes());
            c.extend(v.as_bytes());
        }
        data.extend([132, 0, 0, c.len() as u8]);
        data.extend(c);
        let file = std::env::temp_dir().join(format!("r124-tags-{}", std::process::id()));
        std::fs::write(&file, data).unwrap();
        let mut t = Tags::default();
        t.read(File::open(&file).unwrap()).unwrap();
        std::fs::remove_file(file).unwrap();
        assert_eq!((t.rate, t.bits), (96000, 24));
        assert_eq!(
            (t.genre, t.year, t.composer),
            ("Jazz".into(), "2002".into(), "陈".into())
        );
        assert!(Tags::default().comments(&[255; 16]).is_none());
    }
}
