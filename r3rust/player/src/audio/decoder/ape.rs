// Local Monkey's Audio. Keep at most one compressed frame. Decode small
// blocks so pause, seek and source changes do not wait for a whole frame.
use super::super::*;
use ape_decoder::{decoder::Blocks, ApeDecoder};
use std::io::BufReader;
type Decoder = ApeDecoder<BufReader<File>>;

pub(in crate::audio) fn open(path: &str) -> Option<Decoder> {
    let mut reader = BufReader::new(File::open(path).ok()?);
    let mut sig = [0; 4];
    reader.read_exact(&mut sig).ok()?;
    if &sig != b"MAC " {
        return None;
    }
    reader.rewind().ok()?;
    let d = Decoder::new(reader)
        .map_err(|e| eprintln!("ape: {e}"))
        .ok()?;
    let info = d.info();
    if info.is_big_endian
        || info.is_floating_point
        || !(8000..=384000).contains(&info.sample_rate)
        || info.total_samples == 0
        || info.total_samples > u32::MAX as u64
        || !matches!(info.bits_per_sample, 16 | 24)
    {
        return None;
    }
    Some(d)
}
pub(in crate::audio) fn start(path: &str) -> Option<Arc<Shared>> {
    let decoder = open(path)?;
    let i = decoder.info();
    eprintln!(
        "ape: v{} level={} rate={} bits={} ch={} total={}",
        i.version,
        i.compression_level,
        i.sample_rate,
        i.bits_per_sample,
        i.channels,
        i.total_samples
    );
    let st = Arc::new(Shared {
        path_flags: AtomicU8::new(0),
        peaks: crate::media::Peaks::new(),
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(i.total_samples as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(i.sample_rate),
        channels: AtomicU32::new(i.channels as u32),
        bits: AtomicU32::new(i.bits_per_sample as u32),
        seeks: SeekSlot::default(),
        error: Mutex::new(None),
    });
    let state = st.clone();
    std::thread::Builder::new()
        .name("ape".into())
        .spawn(move || {
            audio_priority();
            if let Err(e) = run(decoder, &state) {
                state.set_error(format!("ape: {e}"))
            }
            state.finished.store(1, Ordering::Release);
            state.closed.store(1, Ordering::Release);
        })
        .ok()?;
    Some(st)
}

#[derive(Default)]
struct Cursor {
    frame: u32,
    skip: usize,
    blocks: Option<Blocks>,
}
impl Cursor {
    fn jump(&mut self, sample: u64, stride: u32) {
        self.blocks = None;
        self.frame = (sample / stride as u64) as u32;
        self.skip = (sample % stride as u64) as usize
    }
    fn read(&mut self, d: &mut Decoder, out: &mut Vec<u8>) -> ape_decoder::ApeResult<Step> {
        if self.frame >= d.total_frames() {
            return Ok(Step::End);
        }
        if self.blocks.is_none() {
            self.blocks = Some(d.begin_blocks(self.frame)?)
        }
        let limit = if self.skip > 0 {
            self.skip.min(1024)
        } else {
            1024
        };
        let n = d.next_blocks(self.blocks.as_mut().unwrap(), out, limit)?;
        if n == 0 {
            self.blocks = None;
            self.frame += 1;
            return Ok(Step::Again);
        }
        if self.skip > 0 {
            self.skip -= n;
            return Ok(Step::Again);
        }
        Ok(Step::Write)
    }
}
enum Step {
    Again,
    Write,
    End,
}
pub(in crate::audio) fn sample24(b: &[u8]) -> i32 {
    i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
}
fn run(mut d: Decoder, st: &Shared) -> Result<(), String> {
    let i = d.info();
    let (ch, rate, bits, total, stride) = (
        i.channels as u32,
        i.sample_rate,
        i.bits_per_sample,
        i.total_samples,
        i.blocks_per_frame,
    );
    let mut caps = [32768; 3];
    let mut rg = [32768; 3];
    if let Ok(Some(tag)) = d.read_tag() {
        caps[1] = peak_cap(tag.get("REPLAYGAIN_TRACK_PEAK"));
        caps[2] = peak_cap(tag.get("REPLAYGAIN_ALBUM_PEAK"));
        rg[1] = replay_gain(tag.get("REPLAYGAIN_TRACK_GAIN"));
        rg[2] = replay_gain(tag.get("REPLAYGAIN_ALBUM_GAIN"));
    }
    let Some((pcm, out_rate)) = open_pcm(ch, rate, bits == 24) else {
        st.output_error("PCM open failed".into());
        return Ok(());
    };
    let mut output = pcm;
    let pcm = &mut output;
    let mut eqc = EqChain::new(out_rate, ch as usize);
    eqc.set_replay_gain(rg, caps);
    let mut cursor = Cursor::default();
    let mut out = Vec::with_capacity(6144);
    let mut wide = Vec::with_capacity(2048);
    let result = loop {
        if st.finished.load(Ordering::Acquire) != 0 {
            break Ok(());
        }
        if let Some(req) = st.seeks.take() {
            let target = req.frame_at(rate).min(total);
            cursor.jump(target, stride);
            pcm_flush(pcm);
            eqc.reset();
            ack_seek(st, &req, target);
        }
        if eqc.waiting(pcm, st) {
            std::thread::sleep(Duration::from_millis(12));
            continue;
        }
        yield_to_flip(pcm, out_rate, cursor.blocks.is_none());
        match cursor.read(&mut d, &mut out) {
            Err(e) => break Err(format!("frame {}: {e}", cursor.frame)),
            Ok(Step::End) => break Ok(()),
            Ok(Step::Again) => continue,
            Ok(Step::Write) => (),
        }
        if st.seeks.pending.load(Ordering::Acquire) || st.finished.load(Ordering::Acquire) != 0 {
            continue;
        }
        let ok = if bits == 24 {
            wide.clear();
            wide.extend(out.chunks_exact(3).map(sample24));
            write24(pcm, &mut wide, st, &mut eqc)
        } else {
            write_pcm(pcm, &mut out, ch, st, &mut eqc)
        };
        if !ok {
            break Ok(());
        }
    };
    unsafe {
        if result.is_ok() && st.finished.load(Ordering::Acquire) == 0 {
            if eqc.flush_rate(pcm, st) {
                pcm.finish(true);
            } else {
                pcm.finish(false);
            }
        } else {
            pcm.finish(false);
        }
        close_output(pcm);
    }
    result
}
#[test]
fn chunk_seek_and_packed_24() {
    let mut c = Cursor::default();
    c.jump(44100 * 173, 73728);
    assert_eq!(c.frame as u64 * 73728 + c.skip as u64, 44100 * 173);
    assert_eq!(sample24(&[255, 255, 127]), 8388607);
    assert_eq!(sample24(&[0, 0, 128]), -8388608);
    assert_eq!(sample24(&[255, 255, 255]), -1);
}

#[test]
fn padded_seek_table_silence_and_corruption() {
    // APE 3.99, stereo 16 bit, one frame. Some encoders reserve unused
    // zero entries at the end of the seek table.
    let mut data = b"MAC ".to_vec();
    for n in [
        3990u32,
        52,
        24,
        8,
        0,
        32,
        0,
        0,
        0,
        0,
        0,
        0,
        1000 | (32 << 16),
        73728,
        3000,
        1,
        16 | (2 << 16),
        44100,
        84,
        0,
        0xb553c94f,
        3,
        0,
        0,
        0,
        0,
        0,
        0,
    ] {
        data.extend_from_slice(&n.to_le_bytes());
    }
    let decode = |bytes: &[u8]| -> ape_decoder::ApeResult<Vec<usize>> {
        let mut d = ApeDecoder::new(std::io::Cursor::new(bytes))?;
        let mut frame = d.begin_blocks(0)?;
        let mut buf = Vec::new();
        let mut sizes = Vec::new();
        while d.next_blocks(&mut frame, &mut buf, 1024)? != 0 {
            assert!(buf.iter().all(|b| *b == 0));
            sizes.push(buf.len());
        }
        Ok(sizes)
    };
    assert_eq!(decode(&data).unwrap(), [4096, 4096, 3808]);
    data[84] ^= 1;
    assert!(matches!(
        decode(&data),
        Err(ape_decoder::ApeError::InvalidChecksum)
    ));
}
