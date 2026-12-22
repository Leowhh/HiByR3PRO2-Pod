//! One low-priority reader, one complete envelope per source/segment.
//! No seeking the playing stream and no UI-thread file operations.
use super::*;
use crate::media::BINS;
use std::time::Instant;
type Bars = [u8; BINS];

// The preview jumps between 70 distant file offsets on the same SD card.
// Give a high-rate stream a head start, including after low-water events.
// Only the preview sleeps. The deadline expires even on open failure/stop.
static RESUME_US: AtomicU32 = AtomicU32::new(0);
const QUIET_US: u32 = 900_000;

pub(super) fn defer_reads() {
    RESUME_US.store(
        (crate::monotonic_us() as u32).wrapping_add(QUIET_US),
        Ordering::Relaxed,
    );
}

fn remaining(deadline: u32, now: u32) -> u32 {
    let left = deadline.wrapping_sub(now);
    if deadline != 0 && left <= QUIET_US {
        left
    } else {
        0
    }
}

fn wait_for_stream(stale: &dyn Fn() -> bool) -> Option<()> {
    loop {
        if stale() {
            return None;
        }
        let deadline = RESUME_US.load(Ordering::Relaxed);
        let left = remaining(deadline, crate::monotonic_us() as u32);
        if left == 0 {
            if deadline != 0 {
                let _ =
                    RESUME_US.compare_exchange(deadline, 0, Ordering::Relaxed, Ordering::Relaxed);
            }
            return Some(());
        }
        std::thread::sleep(Duration::from_micros(left.min(40_000) as u64));
    }
}

#[test]
fn preview_deadline_expires_across_clock_wrap() {
    assert_eq!(remaining(0, u32::MAX), 0);
    assert_eq!(remaining(101, u32::MAX - 98), 200);
    assert_eq!(remaining(101, 102), 0);
    assert_eq!(remaining(101, 101), 0);
}

#[derive(Clone, Copy)]
pub(crate) struct Preview {
    pub(crate) bars: Bars,
    pub(crate) rate: u32,
    pub(crate) bits: u32,
    pub(crate) channels: u32,
    pub(crate) frames: u64,
}
#[derive(Clone, PartialEq, Eq, Debug)]
struct Key {
    path: String,
    start: u32,
    end: u32,
    revision: u64,
}
impl Key {
    fn bounds(&self, rate: u32, total: u64) -> Option<(u64, u64)> {
        let lo = self.start as u64 * rate as u64 / 1000;
        let hi = if self.end == 0 {
            total
        } else {
            (self.end as u64 * rate as u64 / 1000).min(total)
        };
        (hi > lo).then_some((lo, hi))
    }
}
pub struct Worker {
    tx: crate::ui_sync::UiSender<(u32, Key)>,
    rx: crate::ui_sync::UiReceiver<(u32, Preview)>,
    seq: Arc<AtomicU32>,
    current: Option<Key>,
}
impl Worker {
    pub fn new() -> Option<Self> {
        let (tx, inbox) = crate::ui_sync::channel::<(u32, Key)>(16);
        let (reply, rx) = crate::ui_sync::channel(8);
        let seq = Arc::new(AtomicU32::new(0));
        let epoch = seq.clone();
        std::thread::Builder::new()
            .name("wave-reader".into())
            .spawn(move || {
                unsafe {
                    libc::nice(16);
                }
                let mut cache = std::collections::VecDeque::new();
                while let Ok((id, k)) = inbox.recv() {
                    let stale = || epoch.load(Ordering::Relaxed) != id;
                    if stale() {
                        continue;
                    }
                    let Ok(meta) = std::fs::metadata(&k.path) else {
                        continue;
                    };
                    let stamp = (meta.len(), meta.modified().ok());
                    if let Some(&(_, _, bars)) =
                        cache.iter().find(|(key, s, _)| key == &k && *s == stamp)
                    {
                        let _ = reply.send((id, bars));
                        continue;
                    }
                    // Coalesce repeated next/previous key presses.
                    std::thread::sleep(Duration::from_millis(90));
                    if stale() {
                        continue;
                    }
                    let t = Instant::now();
                    if let Some(bars) = scan(&k, &stale) {
                        if stale() {
                            continue;
                        }
                        eprintln!("wave: {} bins in {}ms", BINS, t.elapsed().as_millis());
                        if cache.len() >= 48 {
                            cache.pop_front();
                        }
                        cache.push_back((k, stamp, bars));
                        let _ = reply.send((id, bars));
                    }
                }
            })
            .ok()?;
        Some(Self {
            tx,
            rx,
            seq,
            current: None,
        })
    }
    /// Returns true when the previous envelope must be discarded.
    pub(crate) fn select(&mut self, src: Option<(&str, u32, u32)>, revision: u64) -> bool {
        if self
            .current
            .as_ref()
            .map(|k| (k.path.as_str(), k.start, k.end, k.revision))
            != src.map(|(p, s, e)| (p, s, e, revision))
        {
            let id = self.seq.fetch_add(1, Ordering::Relaxed).wrapping_add(1);

            self.current = src.map(|(p, start, end)| Key {
                path: p.into(),
                start,
                end,
                revision,
            });
            if let Some(key) = self.current.clone() {
                if self.tx.try_send((id, key)).is_err() {
                    self.current = None;
                }
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn take_ready(&self) -> Option<Preview> {
        while let Ok((id, bars)) = self.rx.try_recv() {
            if id == self.seq.load(Ordering::Relaxed) {
                return Some(bars);
            }
        }
        None
    }
}
// Reuse the audio decoder's exact seek table when present. A weak reference
// keeps neither a stopped decoder nor its seek table alive.
static PLAYING_MP3: Mutex<Option<(String, std::sync::Weak<Mp3Index>)>> = Mutex::new(None);
pub(super) fn share_index(path: &str, index: &Arc<Mp3Index>) {
    if let Ok(mut slot) = PLAYING_MP3.try_lock() {
        *slot = Some((path.to_string(), Arc::downgrade(index)))
    }
}
fn mp3_index(path: &str, stale: &dyn Fn() -> bool) -> Option<Arc<Mp3Index>> {
    for _ in 0..12 {
        if stale() {
            return None;
        }
        if let Some(idx) = PLAYING_MP3
            .lock()
            .ok()?
            .as_ref()
            .filter(|(p, _)| p == path)
            .and_then(|(_, w)| w.upgrade())
        {
            return Some(idx);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    build_index_until(path, stale).map(Arc::new)
}
// RMS is more readable on limited or heavily compressed recordings than peak hold.
fn level(samples: impl Iterator<Item = i32>, bits: u32) -> u8 {
    let mut sum = 0u64;
    let mut count = 0;
    for sample in samples {
        let v = (sample >> bits.saturating_sub(15).min(31)).clamp(-16384, 16383);
        sum += (v * v) as u64;
        count += 1
    }
    (crate::canvas::isqrt((sum / count.max(1)) as u32) / 64).min(255) as u8
}
fn midpoint(lo: u64, hi: u64, i: usize) -> u64 {
    lo + (hi - lo) * (2 * i + 1) as u64 / (2 * BINS) as u64
}
fn read_at(f: &mut File, pos: u64, buf: &mut [u8]) -> Option<usize> {
    f.seek(SeekFrom::Start(pos)).ok()?;
    f.read(buf).ok()
}
fn scan(k: &Key, stale: &dyn Fn() -> bool) -> Option<Preview> {
    let mut f = File::open(&k.path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut bars = [0; BINS];
    let mut head = [0; 42];
    f.read_exact(&mut head).ok()?;
    let (rate, bits, channels, frames);
    match &head[..4] {
        b"MAC " => {
            // Probe one short PCM window per independent frame. Never decode
            // from the beginning of the song to reach a later bin.
            let mut d = ape::open(&k.path)?;
            let a = d.info();
            let total = a.total_samples;
            let stride = a.blocks_per_frame as u64;
            let (lo, hi) = k.bounds(a.sample_rate, total)?;
            (rate, bits, channels, frames) = (
                a.sample_rate,
                a.bits_per_sample as u32,
                a.channels as u32,
                hi - lo,
            );
            let mut pcm = Vec::with_capacity(3072);
            let mut prior = None;
            for (n, v) in bars.iter_mut().enumerate() {
                if stale() {
                    return None;
                }
                let pos = midpoint(lo, hi, n);
                let frame = (pos / stride) as u32;
                if let Some((ix, prev)) = prior {
                    if frame == ix {
                        *v = prev;
                        continue;
                    }
                }
                let mut s = d.begin_preview(frame).ok()?;
                let count = d.next_blocks(&mut s, &mut pcm, 512).ok()?;
                if count == 0 {
                    return None;
                }
                *v = if bits == 24 {
                    level(pcm.chunks_exact(3).map(ape::sample24), 24)
                } else {
                    level(
                        pcm.chunks_exact(2)
                            .map(|b| i16::from_le_bytes([b[0], b[1]]) as i32),
                        16,
                    )
                };
                prior = Some((frame, *v));
            }
        }
        b"RIFF" => {
            f.rewind().ok()?;
            let w = parse_wav(&mut f).ok()?;
            let width = (w.bits / 8) as usize;
            let stride = width * w.channels as usize;
            let (lo, hi) = k.bounds(w.rate, w.data_len / stride as u64)?;
            (rate, bits, channels, frames) = (w.rate, w.bits as u32, w.channels as u32, hi - lo);
            let mut buf = [0u8; 6144];
            for (i, bar) in bars.iter_mut().enumerate() {
                if stale() {
                    return None;
                }
                let frame = midpoint(lo, hi, i);
                let size = ((hi - frame) * stride as u64).min(buf.len() as u64) as usize;
                let n = read_at(&mut f, w.data_off + frame * stride as u64, &mut buf[..size])?;
                if n < stride {
                    return None;
                }
                *bar = level(
                    buf[..n]
                        .chunks_exact(width)
                        .step_by(3)
                        .map(|p| i16::from_le_bytes([p[width - 2], p[width - 1]]) as i32),
                    16,
                )
            }
        }
        b"fLaC" => {
            let stream = u64be(&head, 18);
            rate = (stream >> 44) as u32;
            channels = ((stream >> 41) & 7) as u32 + 1;
            bits = ((stream >> 36) & 31) as u32 + 1;
            // Avoid speculative read-ahead for widely spaced probes. This
            // advisory flag applies only to this independently opened file.
            #[cfg(target_os = "linux")]
            if rate > 48000 {
                use std::os::fd::AsRawFd;
                unsafe {
                    libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_RANDOM);
                }
            }
            let total = stream & 0xfffffffff;
            let (lo, hi) = k.bounds(rate, total)?;
            frames = hi - lo;
            let mut start = 4u64;
            let mut points = vec![(0, 0)];
            // Read bounded seek points without loading pictures or oversized metadata.
            for _ in 0..128 {
                let mut hdr = [0; 4];
                if read_at(&mut f, start, &mut hdr)? != 4 {
                    return None;
                }
                let size = (u32::from_be_bytes(hdr) & 0xffffff) as u64;
                start += 4 + size;
                if hdr[0] & 127 == 3 && size <= 65536 {
                    let mut table = vec![0; size as usize];
                    f.read_exact(&mut table).ok()?;
                    for e in table.chunks_exact(18) {
                        let pair = (u64be(e, 0), u64be(e, 8));
                        let prev = points.last()?;
                        if pair.0 > prev.0 && pair.1 > prev.1 && pair.0 < total && pair.1 < len {
                            points.push(pair)
                        }
                    }
                }
                if hdr[0] & 128 != 0 {
                    break;
                }
            }
            let bytes = len.checked_sub(start)?;
            points.retain(|p| p.1 < bytes);
            if points.is_empty() {
                return None;
            }
            points.push((total, bytes));
            let mut buf = vec![0; 64 * 1024];
            let mut valid = [false; BINS];
            let mut guess = 0i64;
            for i in 0..BINS {
                if stale() {
                    return None;
                }
                if rate > 48000 {
                    wait_for_stream(stale)?;
                }
                let target = midpoint(lo, hi, i);
                let j = points.partition_point(|p| p.0 <= target);
                let ((a, b), (c, d)) = (points[j - 1], points[j]);
                let off = b + ((target - a) as u128 * (d - b) as u128 / (c - a) as u128) as u64;
                let offset = (off as i64 + guess).clamp(0, bytes.saturating_sub(1) as i64) as u64;
                let n = read_at(&mut f, start + offset.saturating_sub(8192), &mut buf)?;
                let mut tries = 0;
                for (p, prefix) in buf[..n].windows(4).enumerate() {
                    if prefix[0] != 255
                        || prefix[1] & 254 != 248
                        || prefix[2] >> 4 == 0
                        || prefix[3] & 1 != 0
                    {
                        continue;
                    }
                    tries += 1;
                    if tries > 48 {
                        break;
                    }
                    let mut r = claxon::frame::FrameReader::new(std::io::Cursor::new(&buf[p..n]));
                    let Ok(Some(block)) = r.read_next_or_eof(Vec::new()) else {
                        continue;
                    };
                    let time = block.time();
                    if time >= total || block.duration() == 0 {
                        continue;
                    }
                    if points.len() == 2 {
                        guess += ((target as i64 - time as i64) as i128 * bytes as i128
                            / total as i128) as i64;
                    }
                    if time >= hi || time + block.duration() as u64 <= lo {
                        break;
                    }
                    let from = lo.saturating_sub(time) as u32;
                    let to = (hi - time).min(block.duration() as u64) as u32;
                    let idx = (((time.max(lo) - lo) * BINS as u64) / (hi - lo)) as usize;
                    bars[idx] = level(
                        (from..to)
                            .step_by(7)
                            .flat_map(|s| (0..block.channels()).map(move |ch| (ch, s)))
                            .map(|(ch, s)| block.sample(ch, s)),
                        bits,
                    );
                    valid[idx] = true;
                    break;
                }
            }
            interpolate(&mut bars, &valid)?;
        }
        _ if k.path.to_ascii_lowercase().ends_with(".mp3") => {
            let index = mp3_index(&k.path, stale)?;
            let (lo, hi) = k.bounds(index.first.rate, index.total)?;
            (rate, bits, channels, frames) = (
                index.first.rate,
                0,
                if index.first.mono { 1 } else { 2 },
                hi - lo,
            );
            let mut buf = [0u8; 8192];
            let mut pcm = [0i16; 2304];
            let mut valid = [false; BINS];
            struct Decoder(*mut c_void);
            impl Drop for Decoder {
                fn drop(&mut self) {
                    unsafe { r3mp3_free(self.0) }
                }
            }
            let dec = Decoder(unsafe { r3mp3_new() });
            if dec.0.is_null() {
                return None;
            }
            for (i, bar) in bars.iter_mut().enumerate() {
                if stale() {
                    return None;
                }
                let frame = index
                    .entries
                    .partition_point(|e| e.0 <= midpoint(lo, hi, i))
                    .saturating_sub(1);
                let first = frame.saturating_sub(4);
                let n = read_at(&mut f, index.entries.get(first)?.1, &mut buf)?;
                unsafe { r3mp3_reset(dec.0) }
                let mut off = 0;
                for _ in first..=frame {
                    let (mut used, mut ch, mut hz) = (0, 0, 0);
                    let count = unsafe {
                        r3mp3_decode(
                            dec.0,
                            buf[off..].as_ptr(),
                            (n - off) as i32,
                            pcm.as_mut_ptr(),
                            &mut used,
                            &mut ch,
                            &mut hz,
                        )
                    };
                    if used <= 0 || used as usize > n - off {
                        break;
                    }
                    off += used as usize;
                    if count > 0 && (1..=2).contains(&ch) && count <= 1152 {
                        *bar = level(
                            pcm[..(count * ch) as usize]
                                .iter()
                                .step_by(3)
                                .map(|&v| v as i32),
                            16,
                        );
                        valid[i] = true;
                    }
                    if off >= n {
                        break;
                    }
                }
            }
            interpolate(&mut bars, &valid)?;
        }
        _ => return None,
    }
    Some(Preview {
        bars: shape(bars),
        rate,
        bits,
        channels,
        frames,
    })
}
// Keep a little headroom for the loudest transients. Anchor the middle to the
// song's median, with a minimum span to avoid amplifying quantization noise.
fn shape(bars: Bars) -> Bars {
    let mut sorted = bars;
    sorted.sort_unstable();
    let nonzero = &sorted[sorted.partition_point(|v| *v == 0)..];
    if nonzero.is_empty() {
        return bars;
    }
    let q = |pct: usize| nonzero[(nonzero.len() - 1) * pct / 100] as i32;
    let mid = q(50).max(8);
    let width = (q(90) - q(10)).max(mid / 4).max(7);
    let knee = (mid + width / 2).max(q(90));
    bars.map(|v| {
        let x = v as i32;
        if x == 0 {
            return 0;
        }
        let delta = x - mid;
        let centered = 118 + delta * 125 / (width / 2 + delta.abs());
        let base = (x * 180 / knee).min(220);
        let mapped = (centered * 3 + base) / 4;
        (mapped.clamp(0, 235) * x.min(6) / 6) as u8
    })
}
fn interpolate(b: &mut Bars, valid: &[bool; BINS]) -> Option<()> {
    let mut left = valid.iter().position(|v| *v)?;
    let first = b[left];
    b[..left].fill(first);
    for right in left + 1..BINS {
        if valid[right] {
            for n in left + 1..right {
                b[n] = ((b[left] as usize * (right - n) + b[right] as usize * (n - left))
                    / (right - left)) as u8
            }
            left = right
        }
    }
    let last = b[left];
    b[left + 1..].fill(last);
    Some(())
}
pub fn probe(path: String) -> bool {
    let t = Instant::now();
    let Some(bars) = scan(
        &Key {
            path,
            start: 0,
            end: 0,
            revision: 0,
        },
        &|| false,
    ) else {
        return false;
    };
    eprintln!(
        "format: {} Hz, {} bit, {} ch, {} frames",
        bars.rate, bars.bits, bars.channels, bars.frames
    );
    let bars = bars.bars;
    eprintln!(
        "preview: {} bins, {} nonzero, {}ms",
        bars.len(),
        bars.iter().filter(|&&x| x > 0).count(),
        t.elapsed().as_millis()
    );
    eprintln!("bars {:?}", bars);
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loud_master_keeps_dynamics_and_silence() {
        let input = std::array::from_fn(|i| if i == 0 { 0 } else { 210 + i as u8 % 35 });
        let bars = shape(input);
        assert_eq!(bars[0], 0);
        assert!(bars[34] > bars[1] + 55 && bars.iter().all(|&v| v < 230));
        assert_eq!(shape([0; BINS]), [0; BINS]);
        let flat = shape([247; BINS]);
        assert!(flat[0] < 160 && flat.iter().all(|v| *v == flat[0]));
    }
    #[test]
    fn pcm_preview_covers_future_and_respects_cue() {
        let file = std::env::temp_dir().join(format!("r125-{}.wav", std::process::id()));
        let mut data = b"RIFF".to_vec();
        data.extend(32036u32.to_le_bytes());
        data.extend(b"WAVEfmt ");
        data.extend(16u32.to_le_bytes());
        data.extend([1, 0, 1, 0]);
        data.extend(8000u32.to_le_bytes());
        data.extend(16000u32.to_le_bytes());
        data.extend([2, 0, 16, 0]);
        data.extend(b"data");
        data.extend(32000u32.to_le_bytes());
        for n in 0..16000 {
            data.extend((if n < 8000 { 0i16 } else { 12000i16 }).to_le_bytes())
        }
        std::fs::write(&file, data).unwrap();
        let mut k = Key {
            path: file.to_string_lossy().into(),
            start: 0,
            end: 0,
            revision: 1,
        };
        let b = scan(&k, &|| false).unwrap();
        assert_eq!((b.rate, b.bits, b.channels, b.frames), (8000, 16, 1, 16000));
        let b = b.bars;
        assert_eq!(b[0], 0);
        assert!(b[69] > 70 && b[69] < 230);
        k.end = 1000;
        let cue = scan(&k, &|| false).unwrap();
        assert_eq!(cue.frames, 8000);
        assert_eq!(cue.bars, [0; BINS]);
        k.start = 1000;
        k.end = 0;
        let loud = scan(&k, &|| false).unwrap();
        let loud = loud.bars;
        assert!(loud.iter().all(|&v| v == loud[0] && v > 90 && v < 180));
        assert!(scan(&k, &|| true).is_none());
        std::fs::remove_file(file).unwrap()
    }
    #[test]
    fn preview_compressed_samples() {
        if let Ok(root) = std::env::var("R3_PREVIEW_SAMPLES") {
            for name in ["pause44.flac", "pause96.flac", "pause.mp3"] {
                let path = format!("{root}/{name}");
                let bars = scan(
                    &Key {
                        path,
                        start: 0,
                        end: 0,
                        revision: 0,
                    },
                    &|| false,
                )
                .unwrap();
                assert!(bars.rate > 0 && bars.frames > 0);
                let bars = bars.bars;
                // The pause fixture contains 800 all-zero MP3 payloads.
                if name == "pause.mp3" {
                    assert_eq!(bars, [0; BINS])
                } else {
                    assert!(bars.iter().any(|&b| b > 0), "{name}");
                }
            }
        }
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;

    #[test]
    fn changing_segment_or_revision_invalidates_pending_waveform() {
        let (tx, requests) = crate::ui_sync::channel(2);
        let (responses, rx) = crate::ui_sync::channel(2);
        let mut worker = Worker {
            tx,
            rx,
            seq: Arc::new(AtomicU32::new(0)),
            current: None,
        };
        let first = Some(("album.flac", 0, 5000));
        let second = Some(("album.flac", 5000, 9000));
        assert!(worker.select(first, 10));
        let (old, _) = requests.recv().ok().unwrap();
        assert!(!worker.select(first, 10));
        assert!(worker.select(second, 10));
        let (current, key) = requests.recv().ok().unwrap();
        assert_eq!(key.start, 5000);
        let reply = Preview {
            bars: [1; BINS],
            rate: 44100,
            bits: 16,
            channels: 2,
            frames: 100,
        };
        assert!(responses.send((old, reply)).is_ok());
        assert!(worker.take_ready().is_none());
        assert!(responses.send((current, reply)).is_ok());
        assert_eq!(worker.take_ready().unwrap().frames, 100);
        assert!(worker.select(second, 11));
        assert!(responses.send((current, reply)).is_ok());
        assert!(worker.take_ready().is_none());
        assert!(worker.select(None, 11));
        assert!(!worker.select(None, 11));
    }
}
