//! MPEG frame index, seeking and minimp3 playback.

use super::super::*;

// minimp3（CC0）经 C 壳静态链入：解码器用 -mhard-float 编译走 FPU。
extern "C" {
    pub(in crate::audio) fn r3mp3_new() -> *mut c_void;
    pub(in crate::audio) fn r3mp3_reset(dec: *mut c_void);
    pub(in crate::audio) fn r3mp3_free(dec: *mut c_void);
    pub(in crate::audio) fn r3mp3_decode(
        dec: *mut c_void,
        buf: *const u8,
        len: c_int,
        pcm: *mut i16,
        used: *mut c_int,
        channels: *mut c_int,
        hz: *mut c_int,
    ) -> c_int;
}

// ---- MP3 -----------------------------------------------------------------

#[derive(Clone, Copy)]
pub(in crate::audio) struct Mp3Header {
    pub(in crate::audio) ver1: bool,
    pub(in crate::audio) rate: u32,
    pub(in crate::audio) spf: u32,
    pub(in crate::audio) frame_len: u64,
    pub(in crate::audio) side: usize,
    pub(in crate::audio) mono: bool,
}

/// Parse a Layer III frame header at the start of `b`.
fn mp3_parse(b: &[u8]) -> Option<Mp3Header> {
    if b.len() < 4 || b[0] != 0xff || (b[1] & 0xe0) != 0xe0 {
        return None;
    }
    let ver_bits = (b[1] >> 3) & 3;
    let layer = (b[1] >> 1) & 3;
    if layer != 1 || ver_bits == 1 {
        return None; // Layer III only; 01 is reserved
    }
    let br_idx = (b[2] >> 4) & 0x0f;
    let sr_idx = (b[2] >> 2) & 3;
    let pad = ((b[2] >> 1) & 1) as u64;
    let chan_mode = b[3] >> 6;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let ver1 = ver_bits == 3;
    let shift = if ver1 {
        0
    } else if ver_bits == 2 {
        1
    } else {
        2
    };
    let rate = [44100u32, 48000, 32000][sr_idx as usize] >> shift;
    let kbps = if ver1 {
        [
            0u32, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ][br_idx as usize]
    } else {
        [
            0u32, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160,
        ][br_idx as usize]
    };
    let mono = chan_mode == 3;
    let frame_len = (if ver1 { 144u64 } else { 72 }) * kbps as u64 * 1000 / rate as u64 + pad;
    let side = if ver1 {
        if mono {
            17
        } else {
            32
        }
    } else if mono {
        9
    } else {
        17
    };
    Some(Mp3Header {
        ver1,
        rate,
        spf: if ver1 { 1152 } else { 576 },
        frame_len,
        side,
        mono,
    })
}

pub(in crate::audio) struct Mp3Index {
    pub(in crate::audio) first: Mp3Header,
    pub(in crate::audio) total: u64,
    /// (sample number, byte offset) at each frame start.
    pub(in crate::audio) entries: Vec<(u64, u64)>,
}

/// Walk the frame headers once: exact duration and cheap seeking.
/// 顺序单遍扫描：旧实现每帧都 seek + 重读 8KB，相当于把文件重复读十几遍，
/// 大文件建索引要好几秒。
fn build_mp3_index(path: &str) -> Option<Mp3Index> {
    build_index_until(path, &|| false)
}
/// 跳过文件开头连续的多个 ID3v2 标签，返回首帧搜索起点。
fn mp3_after_id3(f: &mut File, flen: u64) -> Option<u64> {
    let mut start = 0u64;
    for _ in 0..8 {
        if start >= flen {
            break;
        }
        if f.seek(SeekFrom::Start(start)).is_err() {
            return None;
        }
        let mut tag = [0u8; 10];
        if f.read_exact(&mut tag).is_err() {
            break;
        }
        let Some(len) = id3v2_tag_len(&tag) else {
            break;
        };
        let next = start.checked_add(len)?;
        if next > flen {
            break;
        }
        start = next;
    }
    Some(start)
}
pub(in crate::audio) fn build_index_until(
    path: &str,
    stale: &dyn Fn() -> bool,
) -> Option<Mp3Index> {
    let mut f = File::open(path).ok()?;
    let flen = f.metadata().ok()?.len();
    // 索引扫描也必须跳过多标签；否则第二个 ID3 的封面字节里恰好出现
    // 合法帧头时会被当成首帧，采样率/声道/总时长和所有条目都会偏移。
    let start = mp3_after_id3(&mut f, flen)?;
    let mut pos = start;
    let mut samples = 0u64;
    let mut entries: Vec<(u64, u64)> = Vec::new();
    let mut first: Option<Mp3Header> = None;
    let mut buf = vec![0u8; 128 * 1024];
    while pos + 4 <= flen {
        if stale() {
            return None;
        }
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 4 {
            break;
        }
        let mut i = 0usize;
        // 当前帧跨过缓冲区末尾时，直接跳到帧尾再重新读。
        let mut jump: Option<u64> = None;
        while i + 4 <= n {
            if buf[i] == 0xff && (buf[i + 1] & 0xe0) == 0xe0 {
                if let Some(h) = mp3_parse(&buf[i..]) {
                    let fpos = pos + i as u64;
                    if fpos + h.frame_len <= flen {
                        if first.is_none() {
                            first = Some(h);
                        }
                        entries.push((samples, fpos));
                        samples += h.spf as u64;
                        let ni = i + h.frame_len as usize;
                        // 留 3 字节，避免帧头被缓冲区边界切开。
                        if ni + 3 <= n {
                            i = ni;
                        } else {
                            jump = Some(fpos + h.frame_len);
                            break;
                        }
                        continue;
                    }
                }
            }
            i += 1;
        }
        pos = jump.unwrap_or(pos + (n as u64 - 3));
    }
    let first = first?;
    if entries.is_empty() {
        return None;
    }
    Some(Mp3Index {
        first,
        total: samples,
        entries,
    })
}

/// 返回 ID3v2 标签总长度（10 字节头 + 主体 + 可选 footer）；非 ID3 头返回 None。
pub(in crate::audio) fn id3v2_tag_len(tag: &[u8; 10]) -> Option<u64> {
    if &tag[0..3] != b"ID3" {
        return None;
    }
    let size = ((tag[6] as u64 & 0x7f) << 21)
        | ((tag[7] as u64 & 0x7f) << 14)
        | ((tag[8] as u64 & 0x7f) << 7)
        | (tag[9] as u64 & 0x7f);
    Some(10 + size + if tag[5] & 0x10 != 0 { 10 } else { 0 })
}

pub(in crate::audio) fn start_mp3(path: &str) -> Option<Arc<Shared>> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("audio: cannot open mp3 {}: {}", path, e);
            return None;
        }
    };
    // 有些文件会连续拼接多个 ID3v2 标签（本批 soak 在“堆伤.mp3”上遇到
    // 两个标签，首帧位于 ~8.2KB）。必须逐个跳过，不能只看文件头一次。
    let flen = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = mp3_after_id3(&mut f, flen)?;
    if f.seek(SeekFrom::Start(start)).is_err() {
        return None;
    }
    // 标签之间可能还有少量填充/垃圾；给首帧搜索留出足够空间，但不要为
    // 异常文件无限扫描。真正的完整索引仍由 build_mp3_index 负责。
    let mut buf = [0u8; 65536];
    let n = match f.read(&mut buf) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("audio: cannot read mp3 {}: {}", path, e);
            return None;
        }
    };
    let mut hdr = None;
    for i in 0..n.saturating_sub(4) {
        if buf[i] == 0xff {
            if let Some(h) = mp3_parse(&buf[i..]) {
                hdr = Some(h);
                break;
            }
        }
    }
    let hdr = match hdr {
        Some(h) => h,
        None => {
            eprintln!("audio: {}: no MP3 frame header near offset {}", path, start);
            return None;
        }
    };
    let channels = if hdr.mono { 1 } else { 2 };
    let shared = Arc::new(Shared {
        path_flags: AtomicU8::new(0),
        peaks: crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(0),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(hdr.rate),
        channels: AtomicU32::new(channels),
        // MP3 是有损格式，位深记为 0（信息面板显示“有损”）。
        bits: AtomicU32::new(0),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} mp3 ch={} rate={} vbr-index pending",
        path, channels, hdr.rate
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_mp3(&path, st));
    Some(shared)
}

fn run_mp3(path: &str, st: Arc<Shared>) {
    audio_priority();
    let t_idx = std::time::Instant::now();
    let idx = match build_mp3_index(path) {
        Some(i) => i,
        None => {
            st.set_error("mp3: no Layer III frames found".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let idx = Arc::new(idx);
    wave::share_index(path, &idx);
    eprintln!(
        "audio: mp3 index built in {}ms",
        t_idx.elapsed().as_millis()
    );
    let rate = idx.first.rate;
    let channels = if idx.first.mono { 1u32 } else { 2 };
    st.rate.store(rate, Ordering::Relaxed);
    st.channels.store(channels, Ordering::Relaxed);
    st.total_frames
        .store(idx.total.min(u32::MAX as u64) as u32, Ordering::Relaxed);
    eprintln!(
        "audio: mp3 index {} frames, {} samples, {}s",
        idx.entries.len(),
        idx.total,
        idx.total / rate.max(1) as u64
    );
    let (pcm, out_rate) = match open_pcm(channels, rate, false) {
        Some(p) => p,
        None => {
            st.output_error("mp3: snd_pcm_open failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let mut output = pcm;
    let pcm = &mut output;
    let mut eqc = EqChain::new(out_rate, channels as usize);
    let dec = unsafe { r3mp3_new() };
    if dec.is_null() {
        unsafe { close_output(pcm) };
        st.set_error("mp3: cannot allocate decoder".into());
        st.finished.store(1, Ordering::Relaxed);
        st.closed.store(1, Ordering::Relaxed);
        return;
    }
    let mut reader = match File::open(path) {
        Ok(f) => std::io::BufReader::with_capacity(256 * 1024, f),
        Err(e) => {
            unsafe {
                r3mp3_free(dec);
                close_output(pcm);
            }
            st.set_error(format!("mp3 open: {}", e));
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    // minimp3 一次调用解一帧；输入缓冲剩不到 4KB 就续读。
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0usize;
    let mut pos = 0usize;
    let mut at = 0usize; // 下一个待输出帧在索引里的序号
    let mut positioning: Option<Arc<SeekRequest>> = None;
    let mut target = 0usize; // seek 预热：到这个序号才开始输出
    let mut out: Vec<u8> = Vec::with_capacity(1152 * 16 * channels as usize * 2);
    let mut pending = 0usize;
    let mut samples = vec![0i16; 2304];
    let prof = std::env::var_os("R3_AUDIOPROF").is_some();
    let mut prof_n = 0u32;
    let mut prof_us = 0u128;
    'restart: loop {
        if st.finished.load(Ordering::Relaxed) != 0 || at >= idx.entries.len() {
            break;
        }
        // 必须走 BufReader 自己的 seek：直接 get_mut().seek 只改底层文件
        // 位置，BufReader 里残留的旧数据（最多 256KB ≈ 7~8 秒音频）仍会被
        // 先读出来，表现为“seek 之后还要等好几秒才跳到目标位置”。
        if reader.seek(SeekFrom::Start(idx.entries[at].1)).is_err() {
            if let Some(request) = positioning.take() {
                reject_seek(&st, &request);
                st.set_error("MP3 seek failed".to_owned());
            }
            break;
        }
        if let Some(request) = positioning.take() {
            ack_seek(&st, &request, idx.entries[target].0);
        }
        unsafe { r3mp3_reset(dec) };
        len = 0;
        pos = 0;
        out.clear();
        pending = 0;
        loop {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break 'restart;
            }
            if let Some(request) = st.seeks.take() {
                let want = request.frame_at(rate).min(idx.total);
                let s = match idx.entries.binary_search_by(|e| e.0.cmp(&want)) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                // 多退 8 帧预热：MP3 的 bit reservoir 依赖前几帧的数据。
                target = s;
                at = s.saturating_sub(8);
                positioning = Some(request);
                pcm_flush(pcm);
                eqc.reset();
                continue 'restart;
            }
            if eqc.waiting(pcm, &st) {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            if len - pos < 4096 {
                buf.copy_within(pos..len, 0);
                len -= pos;
                pos = 0;
                match reader.read(&mut buf[len..]) {
                    Ok(0) => {
                        if len == 0 {
                            break;
                        }
                    }
                    Ok(n) => len += n,
                    Err(_) => break,
                }
            }
            let t_dec = std::time::Instant::now();
            let mut used = 0i32;
            let mut ch = 0i32;
            let mut hz = 0i32;
            let n = unsafe {
                r3mp3_decode(
                    dec,
                    buf[pos..].as_ptr(),
                    (len - pos) as c_int,
                    samples.as_mut_ptr(),
                    &mut used,
                    &mut ch,
                    &mut hz,
                )
            };
            if prof {
                prof_us += t_dec.elapsed().as_micros();
                prof_n += 1;
                if prof_n >= 100 {
                    eprintln!(
                        "mp3 decode: {} us/frame ({} frames)",
                        prof_us / prof_n as u128,
                        prof_n
                    );
                    prof_n = 0;
                    prof_us = 0;
                }
            }
            if used <= 0 {
                // 没找到帧头：剩的数据不够一帧（EOF/坏流），跳一字节防死循环。
                if len - pos >= buf.len() || len - pos < 4 {
                    break;
                }
                pos += 1;
                continue;
            }
            pos += used as usize;
            // 只要解码器消耗了索引帧就必须前进。 Xing/LAME 头、尾部残帧或
            // 不产出样本的帧也会走到 n==0；若仍停在原索引项，EOF 后外层会
            // 反复 seek 回同一位置，finished 永远不会置位。
            let frame_at = at;
            at = at.saturating_add(1);
            let n = n.max(0) as usize;
            if n == 0 {
                continue;
            }
            if frame_at >= target {
                let ch = ch.clamp(1, 2) as usize;
                let bytes = n * ch * 2;
                let raw =
                    unsafe { std::slice::from_raw_parts(samples.as_ptr() as *const u8, bytes) };
                // 极少数 MP3 会逐帧切换 stereo/mono；输出设备按首帧声道
                // 打开，这里把异常帧转换到目标声道数，避免 PCM 长度对不齐
                // 导致写失败后静默结束或左右声道错位。
                if ch == channels as usize {
                    out.extend_from_slice(raw);
                } else if channels == 1 {
                    for pair in raw.chunks_exact(4) {
                        let l = i16::from_le_bytes([pair[0], pair[1]]) as i32;
                        let r = i16::from_le_bytes([pair[2], pair[3]]) as i32;
                        let m = ((l + r) / 2) as i16;
                        out.extend_from_slice(&m.to_le_bytes());
                    }
                } else {
                    for pair in raw.chunks_exact(2) {
                        out.extend_from_slice(pair);
                        out.extend_from_slice(pair);
                    }
                }
                pending += 1;
                // 攒 4 帧（约 92ms 音频）就写给 ALSA：一次攒太多会让解码
                // 连续占住单核几十毫秒，UI 那边就是一次卡顿。
                if pending >= 4 || frame_at + 1 >= idx.entries.len() {
                    if !write_pcm(pcm, &mut out, channels, &st, &mut eqc) {
                        unsafe {
                            r3mp3_free(dec);
                            close_output(pcm);
                        }
                        st.finished.store(1, Ordering::Relaxed);
                        st.closed.store(1, Ordering::Relaxed);
                        return;
                    }
                    out.clear();
                    pending = 0;
                }
            }
        }
        // 能走到这里说明内层因 EOF、坏数据或无法继续而自然退出。新 seek
        // 已在上面 `continue 'restart`；此处绝不能再从同一个 at 重新开始，
        // 否则尾部无法解码的残帧会形成“seek→读→EOF”的忙循环。
        break;
    }
    // 尾部不足 4 帧或索引尾部含无法解码的条目时，收尾前把已解码 PCM
    // 刷给设备，避免最后一两帧（约 26–78ms）被硬切掉。
    if st.finished.load(Ordering::Relaxed) == 0 && !out.is_empty() {
        if !write_pcm(pcm, &mut out, channels, &st, &mut eqc) {
            st.finished.store(1, Ordering::Relaxed);
        }
        out.clear();
    }
    unsafe {
        r3mp3_free(dec);
        if st.finished.load(Ordering::Relaxed) == 0 {
            if eqc.flush_rate(pcm, &st) {
                pcm.finish(true);
            } else {
                pcm.finish(false);
            }
        } else {
            pcm.finish(false);
        }
        close_output(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: mp3 finished");
}
