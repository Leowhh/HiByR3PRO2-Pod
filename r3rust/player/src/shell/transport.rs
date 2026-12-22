//! Translate playback decisions and service feedback into shell state.

use super::*;

impl Shell {
    /// 选中并播放第 i 首，同时拉起播放器抽屉。
    /// `queue` 是点歌时所在列表的全局曲目下标；空则退化为整个曲库。
    pub(crate) fn play_row(&mut self, i: usize, now: u64, queue: Vec<usize>) {
        if i < self.tracks.len() {
            self.queue = if queue.is_empty() {
                (0..self.tracks.len()).collect()
            } else {
                queue
            };
            self.play_track(i);
            if self.prefs.get("after") == 1 {
                return;
            }
            if self.prefs.get("after") == 2 {
                self.with_app(Route::NowPlaying, |a, h| a.shortcut(h, 13, now));
            }
            self.modal_p = 0;
            self.open_modal(now);
        }
    }

    /// 确保队列可用（老入口/预览工具没有显式传队列时用整个曲库）。
    pub(crate) fn ensure_queue(&mut self) {
        if self.queue.is_empty() && !self.tracks.is_empty() {
            self.queue = (0..self.tracks.len()).collect();
        }
    }

    /// 当前曲目在队列中的位置；找不到时退化为 `sel`。
    pub(super) fn queue_pos(&self, cur: usize) -> usize {
        self.queue
            .iter()
            .position(|&g| g == cur)
            .unwrap_or_else(|| self.queue.iter().position(|&g| g == self.sel).unwrap_or(0))
    }

    /// 按队列位置取全局曲目下标。
    pub(super) fn queue_get(&self, pos: usize) -> Option<usize> {
        if self.queue.is_empty() {
            self.tracks.get(pos).map(|_| pos)
        } else {
            self.queue.get(pos).copied()
        }
    }

    /// APP 里的按压变成了下拉：交给宿主按抽屉手势处理。
    pub(crate) fn begin_player_drag(&mut self, y0: i32, _now: u64) {
        if !self.player_can_collapse() {
            return;
        }
        self.drag = Drag::Modal {
            y0,
            p0: self.modal_p,
            moved: true,
        };
    }

    // ---- 播放服务（所有 APP 共用） ---------------------------------------

    /// 注入系统播放服务。预览工具不调用，只展示 fixture 里的快照。
    pub fn attach_playback(&mut self, api: Arc<dyn PlaybackApi>, state: Arc<SharedState>) {
        self.pb_api = Some(api);
        self.pb_state = Some(state);
        self.pb_gen = 0;
        self.await_gen = None;
        self.poll_playback();
    }

    /// 把服务状态搬进 UI 快照：进度每帧读原子，元数据只在切歌时取一次。
    /// 主循环和 draw 都会调用，保证不重绘时状态也是新的。
    /// 返回值表示当前媒体换了（用于开播后重新下发硬件音量）。
    pub(crate) fn poll_playback(&mut self) -> bool {
        let Some(state) = self.pb_state.clone() else {
            return false;
        };
        let was_pending = self.seek_hold.is_some();
        let old_flags = self.playback.path_flags;
        let old_playing = self.playback.playing;
        let old_error = self.err_seq_seen;
        let gen = state.generation();
        // 刚提交新的 Play：worker 还没切过去，state 里剩的是上一首的状态。
        // 照抄会把"上一首已播完"的 ended 立刻当成新曲结束，触发自动续播把
        // 用户刚点的歌顶掉，进度也会瞬间跳回旧值。等 generation 变了再采信。
        let stale = self.await_gen.is_some_and(|target| gen != target);
        // 恢复态还没有向解码服务提交 Play，服务里的 0 不是“上次进度归零”。
        // 在用户按播放前保留 apply_saved 写入的断点，否则 poll_playback 会
        // 在扫描完成后的第一帧把 pos 覆盖成 0，并由 persist_tick 写回磁盘。
        let keep_resume = self.restored;
        self.playback.path_flags = if stale || keep_resume || !state.is_playing() {
            0
        } else {
            state.path_flags.load(Ordering::Acquire)
        };
        if !stale {
            // 在读取 state.pos 之前取得回执。对应的 Release 在播放服务提交
            // 新进度之后，因而不会有一帧先读到旧位置、再读到新回执而回跳。
            if self.seek_hold.as_ref().is_some_and(|(_, t0, request)| {
                (self.sync_seek && request.published()) || t0.elapsed().as_millis() >= 2_000
            }) {
                self.seek_hold = None;
            }
            self.await_gen = None;
            self.playback.playing = state.is_playing();
            self.playback.ended = state.is_ended();
            if keep_resume {
                // 解码器尚未加载恢复曲目：rate/total 也仍是空状态，必须和
                // pos 一起保留 apply_saved 的值，否则落盘时会除到 rate=1。
            } else {
                self.playback.pos = state.pos.load(Ordering::Relaxed);
                self.playback.total = state.total.load(Ordering::Relaxed);
                self.playback.rate = state.rate.load(Ordering::Relaxed);
                self.playback.channels = state.channels.load(Ordering::Relaxed);
                self.playback.bits = state.bits.load(Ordering::Relaxed);
                // CUE 分轨：绝对位置换成"本轨内位置"，总长换成"本轨长度"。
                // 每次都从服务重新读，所以不会叠加；相对化之后外部一律按相对值处理。
                if let Some(tr) = self.playback.track_index().and_then(|i| self.tracks.get(i)) {
                    if tr.start_ms > 0 || tr.end_ms > 0 {
                        let rate = self.playback.rate.max(1) as u64;
                        let start = tr.start_ms as u64 * rate / 1000;
                        let end = if tr.end_ms > 0 {
                            tr.end_ms as u64 * rate / 1000
                        } else {
                            self.playback.total as u64
                        };
                        self.playback.pos = (self.playback.pos as u64)
                            .saturating_sub(start)
                            .min(u32::MAX as u64)
                            as u32;
                        self.playback.total = end.saturating_sub(start).min(u32::MAX as u64) as u32;
                    }
                }
            }
            // seek 刚发出时解码线程还没落位，`state.pos` 还是旧值；这时若照抄
            // 就会让进度条回弹，暂停状态下更会一直停在旧位置（桌面小组件尤其明显）。
            // target 已经是"本轨内"位置，和上面的相对化一致。
            if let Some((target, _, _)) = &self.seek_hold {
                self.playback.pos = *target;
            }
        }
        // 新错误只提示一次：坏文件被跳过时用户能看见原因，而不是莫名其妙换歌。
        let seq = state.error_seq();
        if seq != self.err_seq_seen {
            self.err_seq_seen = seq;
            let msg = state.error();
            if !msg.is_empty() {
                let text = if msg.chars().count() > 28 {
                    format!("{}…", msg.chars().take(28).collect::<String>())
                } else {
                    msg
                };
                self.show_toast(format!("无法播放：{}", text));
            }
        }
        let changed = if !stale && gen != self.pb_gen {
            self.pb_gen = gen;
            let mut media = state.media();
            // An in-flight decoder can report the pre-scan index. The optimistic
            // selection already contains the correct CUE identity after remapping.
            if let (Some(old), Some(new)) = (self.playback.media.as_ref(), media.as_mut()) {
                if let (Some(i), Some(j)) = (old.track_index(), new.track_index()) {
                    if i != j
                        && old.art_key == new.art_key
                        && self.tracks.get(i).is_some_and(|t| t.path == old.art_key)
                    {
                        Arc::make_mut(new).id = MediaId::Track(i);
                    }
                }
            }
            self.playback.media = media;
            true
        } else {
            false
        };
        if !stale && state.needs_reopen() && !self.restored {
            self.keep_playback_position();
        }
        // 恢复断点：曲目刚加载时 total 还是 0，等元数据到位再 seek。
        // MP3 要单遍建索引，大文件/慢卡可能超过 3 秒；只有加载明确失败、
        // 已结束或超长兜底才放弃，不能把合法的 CUE 起点/断点 seek 丢掉。
        if let Some((sec, t0)) = self.pending_seek.filter(|_| !stale) {
            if state.total.load(Ordering::Relaxed) > 0 {
                self.pending_seek = None;
                self.seek_sec(sec);
            } else if state.is_ended()
                || !state.error().is_empty()
                || t0.elapsed().as_millis() > 30_000
            {
                self.pending_seek = None;
            }
        }
        // CUE 分轨：播到本轨终点就按"播完"处理，交给自动续播切下一首。
        // 提前 200ms 判定，避免把下一轨的开头也放出来。
        if self.playback.playing && !stale {
            if let Some(tr) = self.playback.track_index().and_then(|i| self.tracks.get(i)) {
                if tr.end_ms > 0 {
                    let rate = self.playback.rate.max(1) as u64;
                    // playback.pos 已相对本轨，加上起点还原成文件内的绝对毫秒。
                    let ms = self.playback.pos as u64 * 1000 / rate + tr.start_ms as u64;
                    if ms + 200 >= tr.end_ms as u64 {
                        self.playback.ended = true;
                    }
                }
            }
        }
        changed
            || (was_pending && self.seek_hold.is_none())
            || old_flags != self.playback.path_flags
            || old_playing != self.playback.playing
            || old_error != self.err_seq_seen
    }
    pub(super) fn submit(&mut self, cmd: Command) {
        if let Some(api) = &self.pb_api {
            // The playback worker publishes set_media exactly once for each
            // of these commands. Ignore intermediate EOF and seek state.
            if matches!(
                cmd,
                Command::Play { .. } | Command::Select(_) | Command::Stop
            ) {
                self.await_gen = Some(self.await_gen.unwrap_or(self.pb_gen).wrapping_add(1));
            }
            api.submit(cmd);
        }
    }

    pub(super) fn output_blocked(&self) -> bool {
        self.device.wireless.is_none()
            && (self.device.jacks == Jacks::Empty || self.device.route_failed)
    }

    fn output_hint(&mut self) {
        let message = if self.device.jacks == Jacks::Empty {
            "请先连接耳机"
        } else {
            "请检查输出接口"
        };
        self.show_toast(message.into());
    }

    // Keep the selected title and queue, but don't start PCM, count a play
    // or manufacture a zero-length track end. Replugging alone is silent.
    fn select_paused(&mut self, meta: MediaMeta) {
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = false;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.playback.rate = 0;
        self.playback.path_flags = 0;
        self.playback.bits = 0;
        self.playback.channels = 0;
        self.pending_seek = None;
        self.seek_hold = None;
        self.restored = true;
        self.resume_sec = self.cue_offset_sec();
        self.submit(Command::Select(meta));
        self.output_hint();
    }

    /// 播放本地曲库第 i 首。
    pub(crate) fn play_track(&mut self, i: usize) {
        self.start_track(i, false);
    }

    fn start_track(&mut self, i: usize, resuming: bool) {
        if self.output_blocked() && self.playback.track_index() == Some(i) {
            self.output_hint();
            return;
        }
        if !resuming {
            self.reset_track_options();
        }
        self.session_started = true;
        // 换曲后旧的 seek 目标失效，别让进度条钉在上一首的位置。
        self.seek_hold = None;
        let (title, artist, path, ext) = match self.tracks.get(i) {
            Some(tr) => (
                tr.title.clone(),
                tr.artist.to_string(),
                tr.path.clone(),
                tr.ext.to_string(),
            ),
            None => return,
        };
        // 直接选歌/切歌已经取代启动恢复快照。否则 poll_playback 会继续
        // 保留旧 pos/total，之后按播放还可能走 toggle_play 的恢复分支，
        // 把用户刚选的歌切回旧曲目并套用旧 resume_sec。
        let was_restored = self.restored;
        self.restored = false;
        self.resume_sec = 0;
        // 普通切歌不能继承上一首尚未执行的 seek；恢复播放则由 toggle_play
        // 在本函数返回后写入新的断点，CUE 分轨也在下面设置相对起点。
        if !was_restored {
            self.pending_seek = None;
        }
        // 从队列之外的入口点歌（例如桌面小部件）时，退化为整个曲库。
        if self.queue.is_empty() || !self.queue.contains(&i) {
            self.queue = (0..self.tracks.len()).collect();
        }
        let meta = MediaMeta {
            id: MediaId::Track(i),
            title,
            artist,
            art_key: path.clone(),
            ext,
            kind: MediaKind::Local,
        };
        self.sel = i;
        if self.output_blocked() {
            self.select_paused(meta);
            return;
        }
        self.collection.record(&self.tracks[i]);
        self.save_lists();
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = true;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.submit(Command::Play {
            source: Box::new(FileSource::new(&path)),
            meta,
        });
        // CUE 分轨：加载完成后跳到本轨起点（相对 0 秒，seek_sec 会加回起点）。
        if let Some(tr) = self.tracks.get(i) {
            if tr.start_ms > 0 {
                self.pending_seek = Some((0, std::time::Instant::now()));
            }
        }
    }

    /// 播放任意媒体源：网络电台、在线音乐等 APP 的入口。
    /// 这些 APP 自己维护内容目录，只需要把源和元数据交给服务。
    #[allow(dead_code)]
    pub fn play_source(&mut self, source: Box<dyn MediaSource>, meta: MediaMeta) {
        self.reset_track_options();
        self.start_source(source, meta);
    }

    fn reset_track_options(&mut self) {
        self.prefs.sleep_end = false;
        self.play_next = None;
        self.prefs.ab = None;
        self.prefs.audition = None;
    }

    fn start_source(&mut self, source: Box<dyn MediaSource>, meta: MediaMeta) {
        self.session_started = true;
        self.restored = false;
        self.resume_sec = 0;
        self.pending_seek = None;
        self.seek_hold = None;
        if self.output_blocked()
            && matches!(meta.id, MediaId::Uri(_))
            && matches!(meta.kind, MediaKind::Local)
        {
            self.select_paused(meta);
            return;
        }
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = true;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.submit(Command::Play { source, meta });
    }

    pub(super) fn direct_file(&self) -> Option<&str> {
        let m = self.playback.media.as_ref()?;
        match (&m.id, &m.kind) {
            (MediaId::Uri(path), MediaKind::Local) => Some(path.as_str()),
            _ => None,
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        if !self.playback.playing && self.output_blocked() {
            self.output_hint();
            return;
        }
        if self.playback.ended || self.restored {
            if let Some(path) = self.direct_file() {
                let source = Box::new(FileSource::new(path));
                if let Some(meta) = self.playback.media.as_deref().cloned() {
                    let sec = self.resume_sec;
                    if !self.restored {
                        self.reset_track_options();
                    }
                    self.start_source(source, meta);
                    if sec > 0 {
                        self.pending_seek = Some((sec, std::time::Instant::now()));
                    }
                }
                return;
            }
        }
        // 恢复态：UI 上有上次的曲目，但解码器还没加载。用户点播放才真正开播，
        // 并从断点继续，避免开机就自动出声。
        if self.restored {
            self.restored = false;
            let i = self.playback.track_index().unwrap_or(self.sel);
            let sec = self.resume_sec;
            self.resume_sec = 0;
            if i < self.tracks.len() {
                // Reopening the same decoder must preserve an explicit
                // next track and any controls set while it was stopped.
                self.start_track(i, true);
                if sec > 0 {
                    // 持久化的是文件绝对秒数；分轨要换算回本轨内秒数。
                    let off = self.cue_offset_sec();
                    self.pending_seek = Some((sec.saturating_sub(off), std::time::Instant::now()));
                }
            }
            return;
        }
        if !self.playback.is_loaded() {
            if !self.tracks.is_empty() {
                let i = self.sel.min(self.tracks.len() - 1);
                self.play_track(i);
            }
            return;
        }
        // 已经播完（解码线程已退出）时，Toggle 落到空处什么也不做，直接重放本曲。
        if self.playback.ended {
            let i = self
                .playback
                .track_index()
                .unwrap_or(self.sel)
                .min(self.tracks.len().saturating_sub(1));
            if !self.tracks.is_empty() {
                self.play_track(i);
            }
            return;
        }
        self.submit(Command::Toggle);
    }

    // Restore the timeline without opening PCM. Once playback starts only
    // the actual decoder may update these values.
    pub(crate) fn restore_wave_timing(&mut self, rate: u32, bits: u32, channels: u32, frames: u64) {
        if !self.restored || rate == 0 || frames == 0 {
            return;
        }
        let sec = self.resume_sec.saturating_sub(self.cue_offset_sec());
        let pb = &mut self.playback;
        pb.total = frames.min(u32::MAX as u64) as u32;
        pb.rate = rate;
        pb.bits = bits;
        pb.channels = channels;
        pb.pos = sec.saturating_mul(rate).min(pb.total);
    }

    pub(crate) fn seek_sec(&mut self, sec: u32) {
        if self.playback.is_loaded() {
            let rate = self.playback.rate.max(1);
            // 拖到最末尾时留最后 1 秒：正好落在 EOF 上解码器找不到帧，
            // 反而会变成一次“无效 seek”。
            let end = self.playback.total / rate;
            let sec = if end > 1 { sec.min(end - 1) } else { sec };
            self.playback.pos = sec.saturating_mul(rate);
            // CUE 分轨：对外是"本轨内秒数"，提交给解码器要加回本轨起点。
            if self.restored {
                self.resume_sec = sec.saturating_add(self.cue_offset_sec());
                return;
            }
            let request = SeekRequest::new_ms(
                sec.saturating_mul(1000)
                    .saturating_add(self.cue_offset_ms()),
            );
            self.seek_hold = Some((
                self.playback.pos,
                std::time::Instant::now(),
                request.clone(),
            ));
            self.submit(Command::Seek(request));
        }
    }

    /// 当前曲目的 CUE 起点（毫秒）；普通整轨为 0。
    fn cue_offset_ms(&self) -> u32 {
        self.playback
            .track_index()
            .and_then(|i| self.tracks.get(i))
            .map(|t| t.start_ms)
            .unwrap_or(0)
    }
    /// 当前曲目的 CUE 起点（秒）；普通整轨为 0。用于按秒持久化的断点。
    pub(super) fn cue_offset_sec(&self) -> u32 {
        self.cue_offset_ms() / 1000
    }

    /// 本地曲库的上一首/下一首（流媒体 APP 自己管理播放列表）。
    /// 随机播放时跳到队列里另一首随机曲目。
    pub(super) fn enqueue(&mut self, i: usize, next: bool) {
        let Some(cur) = self
            .playback
            .track_index()
            .filter(|n| *n < self.tracks.len())
        else {
            self.show_toast("请先播放曲库中的歌曲".into());
            return;
        };
        if i >= self.tracks.len() || i == cur {
            self.show_toast("已是当前歌曲".into());
            return;
        }
        self.ensure_queue();
        self.queue.retain(|&id| id != i);
        if !self.queue.contains(&cur) {
            self.queue.insert(0, cur);
        }
        if next {
            let at = self.queue_pos(cur) + 1;
            self.queue.insert(at, i);
            self.play_next = Some(i);
        } else {
            if self.play_next == Some(i) {
                self.play_next = None;
            }
            self.queue.push(i);
        }
        self.persist_now();
        self.show_toast(
            if next {
                "已设为下一首"
            } else {
                "已移至队尾"
            }
            .into(),
        );
    }

    pub(crate) fn next_track(&mut self) {
        if self.direct_file().is_some() {
            self.show_toast("当前为单文件播放".into());
            return;
        }
        self.ensure_queue();
        if self.queue.is_empty() {
            return;
        }
        if let Some(i) = self.play_next.take().filter(|i| self.queue.contains(i)) {
            self.play_track(i);
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        let next = if self.shuffle && n > 1 {
            // 随机选一个不同于当前位置的队列条目。
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + 1) % n;
            }
            p
        } else {
            (pos + 1) % n
        };
        if let Some(gi) = self.queue_get(next) {
            self.play_track(gi);
        }
    }

    pub(crate) fn prev_track(&mut self) {
        if self.direct_file().is_some() {
            self.show_toast("当前为单文件播放".into());
            return;
        }
        self.ensure_queue();
        if self.queue.is_empty() {
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        let prev = if self.shuffle && n > 1 {
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + n - 1) % n;
            }
            p
        } else {
            (pos + n - 1) % n
        };
        if let Some(gi) = self.queue_get(prev) {
            self.play_track(gi);
        }
    }

    /// 一首播完：单曲循环重放本曲，否则按队列续播。
    pub(crate) fn track_ended(&mut self) {
        if self.output_blocked() {
            // A disconnect racing the last buffer must not consume "play next".
            self.playback.playing = false;
            return;
        }
        if self.prefs.sleep_end {
            self.finish_sleep();
            return;
        }
        if self.direct_file().is_some() {
            if self.repeat == Repeat::One && self.playback.total > 0 {
                self.toggle_play();
            }
            return;
        }
        eprintln!(
            "ui: track ended pos={}/{} queue={} repeat={:?}",
            self.playback.pos,
            self.playback.total,
            self.queue.len(),
            self.repeat
        );
        self.ensure_queue();
        // 连续多首 0 时长（坏文件、不支持的编码）就别一直往下跳了，停下来提示。
        if self.playback.total == 0 {
            self.fail_streak += 1;
        } else {
            self.fail_streak = 0;
        }
        if self.fail_streak >= 5 {
            self.fail_streak = 0;
            self.submit(Command::Stop);
            self.playback.playing = false;
            self.playback.ended = false;
            self.playback.pos = 0;
            self.show_toast("连续多首无法播放，已停止".into());
            return;
        }
        if self.queue.is_empty() {
            return;
        }
        if let Some(i) = self.play_next.take().filter(|i| self.queue.contains(i)) {
            self.play_track(i);
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        if self.repeat == Repeat::One {
            self.play_track(cur);
            return;
        }
        // 顺序播放到队列最后一首：列表循环回到第一首，否则停下。
        if !self.shuffle && self.repeat == Repeat::Off && pos + 1 >= n {
            self.submit(Command::Stop);
            self.playback.playing = false;
            self.playback.ended = false;
            self.playback.pos = 0;
            return;
        }
        let next = if self.shuffle && n > 1 {
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + 1) % n;
            }
            p
        } else {
            (pos + 1) % n
        };
        if let Some(gi) = self.queue_get(next) {
            self.play_track(gi);
        }
    }

    /// 切换随机播放；打开时保持当前曲目不变。
    pub(crate) fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
    }

    /// 循环：关 → 列表 → 单曲 → 关。
    pub(crate) fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }

    fn keep_playback_position(&mut self) {
        let rate = self.playback.rate.max(1);
        let rel = self
            .pending_seek
            .take()
            .map(|p| p.0)
            .unwrap_or(self.playback.pos / rate);
        self.resume_sec = rel.saturating_add(self.cue_offset_sec());
        self.playback.pos = rel.saturating_mul(rate);
        self.seek_hold = None;
        self.restored = true;
        self.playback.playing = false;
        self.playback.ended = false;
        self.playback.path_flags = 0;
    }

    /// 仅在后台明确划掉「正在播放」时调用。Select 在播放线程关闭解码和
    /// 输出，保留曲目供桌面、锁屏和实体键手动续播，界面不等待音频收尾。
    pub(super) fn stop_from_player_card(&mut self) {
        if self.restored {
            return;
        }
        let Some(meta) = self.playback.media.as_deref().cloned() else {
            if self.playback.playing {
                self.stop_playback();
            }
            return;
        };
        self.prefs.sleep_end = false;
        self.prefs.ab = None;
        self.prefs.audition = None;
        self.fail_streak = 0;
        self.keep_playback_position();
        self.submit(Command::Select(meta));
    }

    /// 停止播放并清空快照（拔卡时用）。
    pub(crate) fn stop_playback(&mut self) {
        self.prefs.sleep_end = false;
        self.prefs.ab = None;
        self.prefs.audition = None;
        self.submit(Command::Stop);
        self.playback = Snapshot::default();
        // 曲目被删除/拔卡后，旧的恢复态与断点秒数已失效；否则下次点
        // 播放会把已删除曲目的 resume_sec 套到当前选中的曲目上。
        self.restored = false;
        self.resume_sec = 0;
        self.pending_seek = None;
        self.seek_hold = None;
    }
}
