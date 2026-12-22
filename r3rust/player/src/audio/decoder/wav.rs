//! RIFF container and PCM source playback for files and streams.

use super::super::*;

#[derive(Clone, Copy)]
pub(in crate::audio) struct WavInfo {
    pub(in crate::audio) channels: u16,
    pub(in crate::audio) rate: u32,
    pub(in crate::audio) bits: u16,
    pub(in crate::audio) data_off: u64,
    pub(in crate::audio) data_len: u64,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b[o] as u16 | ((b[o + 1] as u16) << 8)
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b[o] as u32 | ((b[o + 1] as u32) << 8) | ((b[o + 2] as u32) << 16) | ((b[o + 3] as u32) << 24)
}

pub(in crate::audio) fn parse_wav(f: &mut dyn ReadSeek) -> Result<WavInfo, String> {
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut info = WavInfo {
        channels: 0,
        rate: 0,
        bits: 0,
        data_off: 0,
        data_len: 0,
    };
    let mut fmt_ok = false;
    loop {
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let size = u32le(&ch, 4) as u64;
        let id = &ch[0..4];
        if id == b"fmt " {
            let mut b = vec![0u8; size.min(64) as usize];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            if size > b.len() as u64 {
                f.seek(SeekFrom::Current((size - b.len() as u64) as i64))
                    .map_err(|e| e.to_string())?;
            }
            if b.len() < 16 {
                return Err("short WAV fmt".into());
            }
            let format = u16le(&b, 0);
            info.channels = u16le(&b, 2);
            info.rate = u32le(&b, 4);
            info.bits = u16le(&b, 14);
            let pcm_ext = format == 0xfffe
                && b.len() >= 40
                && u16le(&b, 16) >= 22
                && u16le(&b, 18) == info.bits
                && b[24..40] == [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
            if (format != 1 && !pcm_ext)
                || !matches!(info.bits, 16 | 24)
                || !(1..=2).contains(&info.channels)
                || u16le(&b, 12) != info.channels * (info.bits / 8)
            {
                return Err("expected mono/stereo 16 or packed 24-bit PCM".into());
            }
            fmt_ok = true;
        } else if id == b"data" {
            let pos = f.stream_position().map_err(|e| e.to_string())?;
            info.data_off = pos;
            let mut len = size;
            // 流式/RF64 WAV 常把 data 长度写成 0 或 0xFFFFFFFF；对可定位
            // 文件按真实剩余字节数裁剪，避免瞬间“播完”或播到 EOF 报读错。
            if let Ok(end) = f.seek(SeekFrom::End(0)) {
                let avail = end.saturating_sub(pos);
                if size == 0 || size == 0xffff_ffff || size > avail {
                    len = avail;
                }
                let _ = f.seek(SeekFrom::Start(pos));
            }
            info.data_len = len;
            break;
        } else {
            f.seek(SeekFrom::Current(size as i64 + (size & 1) as i64))
                .map_err(|e| e.to_string())?;
        }
    }
    if !fmt_ok || info.data_off == 0 || info.channels == 0 || info.rate == 0 {
        return Err("missing fmt/data chunk".into());
    }
    Ok(info)
}

/// 给已解析出格式的 WAV 源起一个解码线程。
pub(in crate::audio) fn start_wav(
    reader: Box<dyn ReadSeek + Send>,
    info: WavInfo,
    label: &str,
) -> Arc<Shared> {
    let block = info.channels as u64 * (info.bits / 8) as u64;
    let shared = Arc::new(Shared {
        path_flags: AtomicU8::new(0),
        peaks: crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new((info.data_len / block) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(info.rate),
        channels: AtomicU32::new(info.channels as u32),
        bits: AtomicU32::new(info.bits as u32),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} ch={} rate={} bits={} frames={}",
        label,
        info.channels,
        info.rate,
        info.bits,
        info.data_len / block
    );
    let st = shared.clone();
    std::thread::spawn(move || run(reader, info, st));
    shared
}

pub(in crate::audio) fn run(mut f: Box<dyn ReadSeek + Send>, info: WavInfo, st: Arc<Shared>) {
    audio_priority();
    if let Err(e) = f.seek(SeekFrom::Start(info.data_off)) {
        st.set_error(format!("seek failed: {}", e));
        st.finished.store(1, Ordering::Relaxed);
        st.closed.store(1, Ordering::Release);
        return;
    }

    let (pcm, out_rate) = match open_pcm(info.channels as u32, info.rate, info.bits == 24) {
        Some(p) => p,
        None => {
            st.output_error("snd_pcm_open/set_params failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Release);
            return;
        }
    };
    let mut output = pcm;
    let pcm = &mut output;
    let mut eqc = EqChain::new(out_rate, info.channels as usize);

    let frames_per_chunk = 2048u64;
    let block = info.channels as u64 * (info.bits / 8) as u64;
    let mut buf = vec![0u8; (frames_per_chunk * block) as usize];
    let mut wide = Vec::<i32>::with_capacity(frames_per_chunk as usize * info.channels as usize);
    let mut remaining = info.data_len;
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(request) = st.seeks.take() {
            let frame = request.frame_at(info.rate);
            if frame <= info.data_len / block
                && f.seek(SeekFrom::Start(info.data_off + frame * block))
                    .is_ok()
            {
                remaining = info.data_len - frame * block;
                ack_seek(&st, &request, frame);
                pcm_flush(pcm);
                eqc.reset();
            } else {
                reject_seek(&st, &request);
            }
        }
        if eqc.waiting(pcm, &st) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let usable = remaining.min(buf.len() as u64) / block * block;
        if usable == 0 {
            break;
        }
        let data = &mut buf[..usable as usize];
        if let Err(e) = f.read_exact(data) {
            st.set_error(format!("read failed: {e}"));
            break;
        }
        remaining -= usable;
        let ok = if info.bits == 24 {
            wide.clear();
            wide.extend(data.chunks_exact(3).map(unpack24));
            write24(pcm, &mut wide, &st, &mut eqc)
        } else {
            write_pcm(pcm, data, info.channels as u32, &st, &mut eqc)
        };
        if !ok {
            unsafe { close_output(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    }
    unsafe {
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
    eprintln!("audio: finished");
}
