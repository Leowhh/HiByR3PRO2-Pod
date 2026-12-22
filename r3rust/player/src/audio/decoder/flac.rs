//! Sample-accurate FLAC stream, seek table and playback.

use super::super::*;

pub(in crate::audio) fn start_flac(path: &str) -> Option<Arc<Shared>> {
    let reader = match claxon::FlacReader::open(path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("audio: {}: {}", path, e);
            return None;
        }
    };
    let si = reader.streaminfo();
    let channels = si.channels.max(1);
    let total = si.samples.unwrap_or(0);
    let rate = si.sample_rate;
    let bits = si.bits_per_sample;
    let caps = [
        32768,
        peak_cap(reader.get_tag("REPLAYGAIN_TRACK_PEAK").next()),
        peak_cap(reader.get_tag("REPLAYGAIN_ALBUM_PEAK").next()),
    ];
    let rg = [
        32768,
        replay_gain(reader.get_tag("REPLAYGAIN_TRACK_GAIN").next()),
        replay_gain(reader.get_tag("REPLAYGAIN_ALBUM_GAIN").next()),
    ];
    drop(reader);
    let shared = Arc::new(Shared {
        path_flags: AtomicU8::new(0),
        peaks: crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(total.min(u32::MAX as u64) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(rate),
        channels: AtomicU32::new(channels),
        bits: AtomicU32::new(bits),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} flac ch={} rate={} bits={} frames={}",
        path, channels, rate, bits, total
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_flac(&path, channels, rate, bits, st, rg, caps));
    Some(shared)
}

// ---- FLAC seeking --------------------------------------------------------

/// Metadata needed to jump into a FLAC stream: where the first frame starts
/// and the seek table (sample number, byte offset relative to that start).
pub(in crate::audio) struct FlacIndex {
    audio_start: u64,
    seek: Vec<(u64, u64)>,
}

pub(in crate::audio) fn u64be(b: &[u8], o: usize) -> u64 {
    let mut v = 0u64;
    for i in 0..8 {
        v = (v << 8) | b[o + i] as u64;
    }
    v
}

pub(in crate::audio) fn parse_flac_index(path: &str) -> Option<FlacIndex> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    if &hdr != b"fLaC" {
        return None;
    }
    let mut seek = Vec::new();
    loop {
        let mut bh = [0u8; 4];
        f.read_exact(&mut bh).ok()?;
        let last = bh[0] & 0x80 != 0;
        let ty = bh[0] & 0x7f;
        let len = ((bh[1] as usize) << 16) | ((bh[2] as usize) << 8) | bh[3] as usize;
        if ty == 3 {
            let mut buf = vec![0u8; len];
            f.read_exact(&mut buf).ok()?;
            for e in buf.chunks_exact(18) {
                let s = u64be(e, 0);
                let o = u64be(e, 8);
                if s != u64::MAX {
                    seek.push((s, o));
                }
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    let audio_start = f.stream_position().ok()?;
    Some(FlacIndex { audio_start, seek })
}

/// Scan forward for a FLAC frame sync (0xFF 0xF8/0xF9).
fn find_sync(path: &str, from: u64) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = from;
    let mut buf = vec![0u8; 64 * 1024];
    while pos + 1 < len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 2 {
            return None;
        }
        for i in 0..n - 1 {
            if buf[i] == 0xff && (buf[i + 1] & 0xfe) == 0xf8 {
                return Some(pos + i as u64);
            }
        }
        pos += (n - 1) as u64;
    }
    None
}

/// A FLAC frame stream that can start at an arbitrary sample position.
pub(in crate::audio) struct FlacSource {
    fr: claxon::frame::FrameReader<claxon::input::BufferedReader<File>>,
    pub(in crate::audio) block: Option<claxon::Block>,
    pub(in crate::audio) pos: u32,
    pub(in crate::audio) skip: u32,
}

impl FlacSource {
    pub(in crate::audio) fn open(
        path: &str,
        target: u64,
        total: u64,
        index: &Option<FlacIndex>,
    ) -> Option<FlacSource> {
        let f = File::open(path).ok()?;
        let flen = f.metadata().ok()?.len();
        drop(f);
        let (astart, table): (u64, &[(u64, u64)]) = match index {
            Some(ix) => (ix.audio_start, &ix.seek[..]),
            None => (0, &[]),
        };
        let mut start = astart;
        if !table.is_empty() {
            let mut off = 0u64;
            for &(s, o) in table {
                if s <= target {
                    off = o;
                } else {
                    break;
                }
            }
            start = astart.saturating_add(off);
        } else if total > 0 && flen > astart {
            // Bitrate is roughly constant: jump proportionally and keep a
            // margin so decoding starts before the target and skips ahead.
            let frac = (target.min(total) as u128 * (flen - astart) as u128 / total as u128) as u64;
            start = astart + frac.saturating_sub(160 * 1024);
        }
        let mut pos = start;
        for _ in 0..256 {
            if pos >= flen {
                break;
            }
            if let Some(src) = Self::try_at(path, pos, target, total) {
                return Some(src);
            }
            pos = find_sync(path, pos + 1)?;
        }
        None
    }

    fn try_at(path: &str, pos: u64, target: u64, total: u64) -> Option<FlacSource> {
        let mut f = File::open(path).ok()?;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut fr = claxon::frame::FrameReader::new(claxon::input::BufferedReader::new(f));
        let block = match fr.read_next_or_eof(Vec::new()) {
            Ok(Some(b)) => b,
            _ => return None,
        };
        let time = block.time();
        if block.duration() == 0 {
            return None;
        }
        if total > 0 && time > total {
            return None; // a false sync: frame number beyond the stream
        }
        let skip = if target > time {
            (target - time).min(u32::MAX as u64) as u32
        } else {
            0
        };
        eprintln!(
            "flac seek: at byte {} -> sample {} (target {}), skip {}",
            pos, time, target, skip
        );
        Some(FlacSource {
            fr,
            block: Some(block),
            pos: 0,
            skip,
        })
    }

    // Advance by contiguous channel spans. Keep the 1024-frame write and
    // command boundary independent of the codec block size, including seeks.
    pub(in crate::audio) fn read_chunk(
        &mut self,
        frames: usize,
        channels: usize,
        bits: u32,
        narrow: &mut Vec<u8>,
        wide: &mut Vec<i32>,
    ) -> usize {
        narrow.clear();
        wide.clear();
        let mut done = 0;
        while done < frames {
            let Some(block) = self.block.as_ref() else {
                break;
            };
            let skip = self.skip.min(block.duration() - self.pos);
            self.pos += skip;
            self.skip -= skip;
            if self.pos == block.duration() {
                let buf = self.block.take().unwrap().into_buffer();
                self.block = self.fr.read_next_or_eof(buf).ok().flatten();
                self.pos = 0;
                continue;
            }
            let start = self.pos as usize;
            let count = (frames - done).min(block.duration() as usize - start);
            let left = &block.channel(0)[start..start + count];
            let right = if block.channels() > 1 {
                &block.channel(1)[start..start + count]
            } else {
                left
            };
            if bits == 24 && channels == 2 {
                let base = wide.len();
                wide.resize(base + 2 * count, 0);
                for ((pair, &l), &r) in wide[base..].chunks_exact_mut(2).zip(left).zip(right) {
                    pair[0] = l.clamp(-8388608, 8388607);
                    pair[1] = r.clamp(-8388608, 8388607);
                }
            } else {
                for (&l, &r) in left.iter().zip(right) {
                    for &v in &[l, r][..channels] {
                        if bits > 16 {
                            let x = (v >> bits.saturating_sub(24)) << 24u32.saturating_sub(bits);
                            wide.push(x.clamp(-8388608, 8388607));
                        } else {
                            let x = (v << (16 - bits)).clamp(-32768, 32767) as i16;
                            narrow.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                }
            }
            done += count;
            self.pos += count as u32;
        }
        done
    }
}

fn run_flac(
    path: &str,
    channels: u32,
    rate: u32,
    bits: u32,
    st: Arc<Shared>,
    rg: [i32; 3],
    caps: [i32; 3],
) {
    audio_priority();
    let total = st.total_frames.load(Ordering::Relaxed) as u64;
    let index = parse_flac_index(path);
    let out_ch = channels.clamp(1, 2);
    let mut src = match FlacSource::open(path, 0, total, &index) {
        Some(s) => s,
        None => {
            st.set_error("flac: cannot locate audio frames".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let (pcm, out_rate) = match open_pcm(out_ch, rate, bits > 16) {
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
    let mut eqc = EqChain::new(out_rate, out_ch as usize);
    eqc.set_replay_gain(rg, caps);
    let bpf = out_ch as usize * 2;
    // 1024 帧（约 23ms）一写：分块小一点，解码和 UI 才好交替上核心。
    let chunk_frames = 1024usize;
    let chunk_bytes = chunk_frames * bpf;
    let mut out: Vec<u8> = Vec::with_capacity(chunk_bytes + 8);
    let mut wide = Vec::<i32>::with_capacity(chunk_frames * out_ch as usize);
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        while eqc.waiting(pcm, &st) {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break;
            }
            if let Some(request) = st.seeks.take() {
                let target = request.frame_at(rate);
                match FlacSource::open(path, target, total, &index) {
                    Some(ns) => {
                        src = ns;
                        ack_seek(&st, &request, target);
                        pcm_flush(pcm);
                        eqc.reset();
                    }
                    None => {
                        eprintln!("flac seek: cannot locate frame at {} (paused)", target);
                        reject_seek(&st, &request);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(request) = st.seeks.take() {
            let target = request.frame_at(rate);
            match FlacSource::open(path, target, total, &index) {
                Some(ns) => {
                    src = ns;
                    ack_seek(&st, &request, target);
                    pcm_flush(pcm);
                    eqc.reset();
                }
                None => {
                    eprintln!("flac seek: cannot locate frame at {}", target);
                    reject_seek(&st, &request);
                }
            }
        }
        let boundary = src
            .block
            .as_ref()
            .is_none_or(|b| b.duration().saturating_sub(src.pos) < chunk_frames as u32);
        yield_to_flip(pcm, out_rate, boundary);
        let count = src.read_chunk(chunk_frames, out_ch as usize, bits, &mut out, &mut wide);
        if count == 0 {
            break;
        }
        let eof = count < chunk_frames;
        let ok = if bits > 16 {
            write24(pcm, &mut wide, &st, &mut eqc)
        } else {
            write_pcm(pcm, &mut out, out_ch, &st, &mut eqc)
        };
        if !ok {
            unsafe { close_output(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
        if eof {
            break;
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
