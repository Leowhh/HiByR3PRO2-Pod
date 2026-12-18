//! Read only the bounded tag blocks needed for library facets, on demand.
//! Never walk the card or decode cover images on the touch thread.
use super::*;
use std::{
    collections::BTreeMap,
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};
pub(super) const FACETS: [&str; 5] = ["音乐流派", "年代与年份", "作曲家", "高解析度", "音频格式"];
use crate::metadata::Tags;
pub(super) type Groups = Vec<(String, Vec<usize>)>;
type Results = [Groups; 4];
#[derive(Default)]
pub(super) struct Index {
    pub data: Option<Results>,
    pub formats: Groups,
    pub failed: bool,
    pub rx: Option<crate::ui_sync::UiReceiver<Option<Results>>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Index {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Index {
    pub fn start(&mut self, h: &Shell, k: usize) {
        if k == 4 {
            if self.formats.is_empty() {
                let mut formats = BTreeMap::<String, Vec<usize>>::new();
                for (i, t) in h.tracks.iter().enumerate() {
                    formats
                        .entry(if t.ext.is_empty() {
                            "未知格式".into()
                        } else {
                            t.ext.to_ascii_uppercase()
                        })
                        .or_default()
                        .push(i)
                }
                self.formats = formats.into_iter().collect();
            }
            return;
        }
        if self.data.is_some() || self.rx.is_some() {
            return;
        }
        self.failed = false;
        let (tx, rx) = crate::ui_sync::channel(8);
        let tracks = h.tracks.clone();
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        self.rx = Some(rx);
        if std::thread::Builder::new()
            .name("music-tags".into())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                unsafe {
                    libc::nice(15);
                }
                let mut maps: [BTreeMap<String, Vec<usize>>; 4] = Default::default();
                let mut last = "";
                let mut t = Tags::default();
                for (i, tr) in tracks.iter().enumerate() {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if last != tr.path {
                        last = &tr.path;
                        t = Tags::default();
                        if let Ok(f) = File::open(last) {
                            t.read(f);
                        }
                    }
                    for (m, v) in maps.iter_mut().zip([&t.genre, &t.year, &t.composer]) {
                        m.entry(if v.is_empty() {
                            "未标注".into()
                        } else {
                            v.clone()
                        })
                        .or_default()
                        .push(i)
                    }
                    if let Some(label) = t.high_resolution(&tr.ext) {
                        maps[3].entry(label).or_default().push(i);
                    }
                    if i % 24 == 23 {
                        std::thread::sleep(std::time::Duration::from_millis(8))
                    }
                }
                let mut groups = maps.map(|m| m.into_iter().collect::<Groups>());
                for (n, g) in groups.iter_mut().enumerate() {
                    if n == 1 {
                        g.reverse();
                    }
                    if let Some(i) = g.iter().position(|p| p.0 == "未标注") {
                        let unknown = g.remove(i);
                        g.push(unknown)
                    }
                }
                let _ = tx.send(Some(groups));
            })
            .is_err()
        {
            self.failed = true;
            self.rx = None
        }
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Err(crate::ui_sync::TryRecvError::Empty) => return false,
            Ok(data) => self.data = data,
            Err(_) => self.failed = true,
        }
        self.rx = None;
        true
    }
    pub fn get(&self, k: usize) -> &[(String, Vec<usize>)] {
        if k == 4 {
            &self.formats
        } else {
            self.data.as_ref().map_or(&[], |d| d[k].as_slice())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
