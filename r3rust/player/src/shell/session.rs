//! Resume checkpoints, saved queues and preference application.

use super::*;

impl Shell {
    // ---- 播放状态持久化（Sprint 1 FR-1.1） ---------------------------------

    /// 指定状态文件；为空表示不持久化（预览工具）。
    /// 这里不立刻写盘：启动阶段曲库还没就绪，写了会用空状态覆盖上次的记录。
    pub fn set_persist_path(&mut self, path: &str) {
        self.persist_path = Some(path.to_string());
        self.last_snapshot = None;
        self.state_writer = if std::env::var_os("R3_UX_SAVE").is_none_or(|v| v != "0") {
            let failed = self.write_failed.clone();
            writer::LatestWriter::new("r3-state", move |(path, text): (String, String)| {
                if let Err(e) = writer::replace(&path, &text) {
                    failed.store(true, Ordering::Release);
                    eprintln!("state write failed: {e}");
                }
            })
            .map_err(|e| eprintln!("state writer unavailable: {e}"))
            .ok()
        } else {
            None
        };
        self.last_write = std::time::Instant::now();
    }

    /// 生成状态文本。队列等于整个曲库时只存标记，不存几千条路径。
    pub(super) fn persist_text(&self) -> String {
        let cur = self.playback.track_index().unwrap_or(self.sel);
        // 分轨的 pos 是"本轨内"位置，落盘要还原成文件绝对秒数。
        let pos = self.playback.pos / self.playback.rate.max(1) + self.cue_offset_sec();
        let rep = match self.repeat {
            Repeat::Off => 0u8,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        let all = self.queue.len() == self.tracks.len()
            && self.queue.iter().enumerate().all(|(i, q)| *q == i);
        let mut s = String::with_capacity(256);
        s.push_str("v1\n");
        s.push_str(&format!(
            "active={}\n",
            u8::from(self.playback.playing && !self.device.line && self.device.wireless.is_none())
        ));
        s.push_str(&format!("cur={}\n", cur));
        s.push_str(&format!("sel={}\n", self.sel));
        s.push_str(&format!("pos={}\n", pos));
        s.push_str(&format!("shuffle={}\n", u8::from(self.shuffle)));
        s.push_str(&format!("repeat={}\n", rep));
        s.push_str(&format!("sort={}\n", self.lib_sort));
        for h in &self.search_hist {
            s.push_str("sh=");
            s.push_str(h);
            s.push('\n');
        }
        s.push_str(&format!("vol={}\nvolume_role=po\n", self.wired_volume()));
        s.push_str(&format!("queue_all={}\n", u8::from(all)));
        if !all {
            // 大队列按曲目下标存：排序后的“全部歌曲”动辄几千条，
            // 一条路径一行会把状态文件写到几百 KB，每次切歌都落盘太伤卡。
            // 同一份音频可包含多条 CUE 分轨。只保存路径会把它们全都恢复为
            // 第一轨。复用现有的下标格式，普通短队列仍按路径跨扫描恢复。
            if self.queue.len() >= 64
                || self.queue.iter().any(|&i| {
                    self.tracks
                        .get(i)
                        .is_some_and(|t| t.start_ms > 0 || t.end_ms > 0)
                })
            {
                s.push_str("qidx=");
                for (i, q) in self.queue.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    s.push_str(&q.to_string());
                }
                s.push('\n');
            } else {
                for q in &self.queue {
                    if let Some(tr) = self.tracks.get(*q) {
                        s.push_str("q=");
                        s.push_str(&tr.path);
                        s.push('\n');
                    }
                }
            }
        }
        s
    }

    /// 原子落盘：先写 .tmp 再 rename，避免断电留下半个文件。
    fn persist_write(&mut self) {
        // A temporary file must never overwrite the indexed track's resume point.
        if self.direct_file().is_some() {
            return;
        }
        let Some(path) = self.persist_path.clone() else {
            return;
        };
        let text = self.persist_text();
        if self.write_failed.swap(false, Ordering::AcqRel)
            || self.last_snapshot.as_ref() != Some(&text)
        {
            if let Some(writer) = &self.state_writer {
                writer.submit((path, text.clone()));
            } else if let Err(e) = writer::replace(&path, &text) {
                eprintln!("state write failed: {e}");
                return;
            }
            self.last_snapshot = Some(text);
        }
        self.last_key = self.persist_key();
        self.last_write = std::time::Instant::now();
    }

    fn persist_key(&self) -> (usize, bool, u8, bool, i32, u8) {
        let rep = match self.repeat {
            Repeat::Off => 0u8,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        (
            self.sel,
            self.playback.playing,
            rep,
            self.shuffle,
            self.vol,
            self.lib_sort,
        )
    }

    /// 每帧调用：切歌/暂停/切模式立即写，其余最多 5 秒一次。
    pub fn persist_tick(&mut self) {
        // 曲库还没就绪时不要写：否则会用空状态覆盖上次的断点记录。
        if self.persist_path.is_none() || self.tracks.is_empty() {
            return;
        }
        if self.persist_key() == self.last_key
            && (self.last_write.elapsed().as_secs() < 5
                || self.drag != Drag::None
                || self.needs_frame(self.now))
        {
            return;
        }
        self.persist_write();
    }

    /// Keep the current queue through a same-card remount, always paused.
    /// A new selection while the worker is running still wins.
    pub(crate) fn detach_session(&mut self) -> Option<String> {
        if self.tracks.is_empty() || self.direct_file().is_some() {
            return None;
        }
        self.session_started = false;
        Some(self.persist_text().replacen("active=1\n", "active=0\n", 1))
    }

    /// 立即提交最新快照，退出时由 writer 排空。
    pub fn persist_now(&mut self) {
        self.persist_write();
    }

    /// 启动时先恢复不依赖曲库下标 的偏好；队列与断点等扫描完成后再恢复。
    /// 这些字段只在启动阶段写入，避免扫描完成时覆盖用户已经进行的操作。
    pub fn apply_saved_prefs(&mut self, text: &str) {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "shuffle" => self.shuffle = v == "1",
                "repeat" => {
                    self.repeat = match v.parse().unwrap_or(0u8) {
                        1 => Repeat::All,
                        2 => Repeat::One,
                        _ => Repeat::Off,
                    }
                }
                "vol" => {
                    if let Ok(v) = v.parse::<i32>() {
                        self.vol = v.clamp(0, self.cap());
                    }
                }
                "sort" => {
                    if let Ok(v) = v.parse::<u8>() {
                        self.lib_sort = v.min(3);
                    }
                }
                "sh" => self.search_hist.push(v.to_string()),
                _ => {}
            }
        }
    }

    /// 曲库就绪后恢复上次的队列、曲目与断点（只执行一次）。
    /// `session_started` 表示用户已在扫描完成前点歌或切模式；此时旧快照
    /// 不能再接管当前播放，否则会把进度/曲目重置，并重新进入未加载的恢复态。
    pub fn apply_saved(&mut self, text: &str) {
        if self.prefs.get("resume") == 0
            || self.restored
            || self.session_started
            || self.tracks.is_empty()
        {
            return;
        }
        let mut cur: Option<usize> = None;
        let mut sel: Option<usize> = None;
        let mut pos = 0u32;
        let mut queue_all = false;
        let mut paths: Vec<String> = Vec::new();
        let mut idxs: Option<Vec<usize>> = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "cur" => cur = v.parse().ok(),
                "sel" => sel = v.parse().ok(),
                "pos" => pos = v.parse().unwrap_or(0),
                "queue_all" => queue_all = v == "1",
                "q" => paths.push(v.to_string()),
                "qidx" => {
                    idxs = Some(v.split(',').filter_map(|x| x.parse().ok()).collect());
                }
                _ => {}
            }
        }
        if queue_all {
            self.queue = (0..self.tracks.len()).collect();
        } else if let Some(ix) = idxs {
            // 下标队列：曲库被重新扫描后越界项直接丢弃。
            self.queue = ix.into_iter().filter(|i| *i < self.tracks.len()).collect();
        } else {
            let mut q = Vec::with_capacity(paths.len());
            for p in &paths {
                if let Some(i) = self.tracks.iter().position(|t| &t.path == p) {
                    q.push(i);
                }
            }
            self.queue = q;
        }
        let cur_idx = cur.filter(|i| *i < self.tracks.len());
        if let Some(i) = cur_idx {
            let tr = &self.tracks[i];
            self.sel = i;
            self.playback.media = Some(Arc::new(MediaMeta {
                id: MediaId::Track(i),
                title: tr.title.clone(),
                artist: tr.artist.to_string(),
                art_key: tr.path.clone(),
                ext: tr.ext.to_string(),
                kind: MediaKind::Local,
            }));
            self.playback.playing = false;
            self.playback.ended = false;
            if self.prefs.get("resume") == 1 {
                pos = tr.start_ms / 1000;
            }
            // 时长要等真正加载才知道；先用 44.1k 把断点秒数显示出来。
            self.playback.rate = 44_100;
            // 快照按文件绝对秒保存。解码器未加载时 UI 也要使用轨内相对位置，
            // 否则 persist_tick 每次重启都会再叠加一次分轨起点。
            self.playback.pos = pos
                .saturating_sub(tr.start_ms / 1000)
                .saturating_mul(44_100);
            self.playback.total = 0;
            self.resume_sec = pos;
            self.restored = true;
            if self.prefs.get("auto") == 1 && text.lines().any(|l| l == "active=1") {
                self.toggle_play()
            }
        } else if let Some(i) = sel.filter(|i| *i < self.tracks.len()) {
            self.sel = i;
        }
        self.last_key = (usize::MAX, false, 0, false, -1, 0);
    }

    // Legacy snapshots mixed LO and PO. Never reuse a loud LO setting on
    // the first PO boot. A user-set PO value is independent thereafter.
    pub(crate) fn migrate_volume(&mut self, text: &str) -> bool {
        if text.lines().any(|l| l == "volume_role=po") {
            return false;
        }
        self.vol = self.vol.min(15).min(self.cap());
        true
    }
}


#[test]
fn same_card_remaps_the_queue_and_resumes_paused() {
    let mut shell = Shell::new();
    let mut tracks = vec![Track::from_path("/b.wav"), Track::from_path("/c.wav")];
    shell.set_tracks(tracks.clone());
    shell.apply_saved("v1\nactive=0\ncur=1\npos=7\nqidx=1,0\n");
    shell.playback.playing = true;
    shell.session_started = true;
    let mut checkpoint = shell.detach_session().unwrap();
    assert!(checkpoint.contains("active=0\n"));
    shell.stop_playback();
    shell.set_tracks(Vec::new());
    let old = tracks.clone();
    tracks.insert(0, Track::from_path("/a.wav"));
    crate::services::library::remap_snapshot(&mut checkpoint, &old, &tracks);
    shell.set_tracks(tracks);
    shell.apply_saved(&checkpoint);
    assert_eq!(shell.sel, 2);
    assert_eq!(shell.queue, [2, 1]);
    assert_eq!(shell.resume_sec, 7);
    assert!(!shell.playback.playing);
}
