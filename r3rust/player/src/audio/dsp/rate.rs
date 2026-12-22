//! Streaming WSOLA. Only the distance between successive windows changes.
//! Both channels share the same splice. Unity bypasses all processing.
#[derive(Default)]
pub(super) struct Rate {
    input: Vec<u8>,
    tail: Vec<u8>,
    out: Vec<u8>,
    ch: usize,
    size: usize,
    rate: usize,
    step: usize,
    base: u64,
    total: u64,
    made: u64,
}
#[inline(always)]
fn sample(bytes: &[u8]) -> i32 {
    if bytes.len() == 2 {
        i16::from_le_bytes([bytes[0], bytes[1]]) as i32
    } else {
        i32::from_le_bytes(bytes.try_into().unwrap())
    }
}
impl Rate {
    pub(super) fn reset(&mut self) {
        self.input.clear();
        self.tail.clear();
        self.base = 0;
        self.total = 0;
        self.made = 0;
    }
    pub(super) fn finish(&mut self) -> (&mut [u8], usize) {
        self.out.clear();
        if self.total > 0 {
            self.render(true);
            self.reset();
        }
        (&mut self.out, self.size)
    }
    pub(super) fn process<'a>(
        &'a mut self,
        data: &'a mut [u8],
        ch: usize,
        size: usize,
        hz: u32,
        speed: usize,
        flush: bool,
    ) -> &'a mut [u8] {
        let rate = hz as usize;
        let step = speed.clamp(50, 200);
        if !matches!(ch, 1 | 2)
            || !matches!(size, 2 | 4)
            || rate == 0
            || data.len() % (ch * size) != 0
        {
            self.reset();
            return data;
        }
        self.out.clear();
        if (ch, size, rate) != (self.ch, self.size, self.rate) {
            self.reset();
        }
        if self.total > 0 && self.step != step {
            self.render(true);
            self.reset();
        }
        if step == 100 {
            if self.out.is_empty() {
                return data;
            }
            self.out.extend_from_slice(data);
        } else {
            self.ch = ch;
            self.size = size;
            self.step = step;
            self.rate = rate;
            self.input.extend_from_slice(data);
            self.total += (data.len() / (ch * size)) as u64;
            self.render(flush);
            if flush {
                self.reset();
            }
        }
        &mut self.out
    }
    // Coarse scan on a short, decimated reference, then refine to one frame.
    // Keep the full bit depth for synthesis. Only the search uses reduced precision.
    fn align(&self, lo: usize, mid: usize, hi: usize, bpf: usize) -> usize {
        if self.tail.is_empty() || lo == hi {
            return mid;
        }
        let frames = self.tail.len() / bpf;
        let stride = (self.rate / 8000).max(1);
        let skip = if self.size == 4 { 9 } else { 1 };
        let mut refs = [(0usize, 0i32); 96];
        let mut n = 0;
        let count = frames.min(48);
        for j in 0..count {
            let pos = j * frames / count * bpf;
            for k in 0..self.ch {
                let i = pos + k * self.size;
                refs[n] = (i, sample(&self.tail[i..i + self.size]) >> skip);
                n += 1;
            }
        }
        let score = |at: usize, limit: u64| {
            let src = &self.input[at * bpf..];
            let mut sum = 0u64;
            for &(i, v) in &refs[..n] {
                let delta = (sample(&src[i..i + self.size]) >> skip) - v;
                sum += (delta * delta) as u64;
                if sum >= limit {
                    break;
                }
            }
            sum
        };
        let mut best = mid;
        let mut cost = score(mid, u64::MAX);
        if cost == 0 {
            return best;
        }
        for i in (lo..=hi).step_by(stride) {
            let s = score(i, cost);
            if s < cost {
                cost = s;
                best = i;
            }
        }
        if stride > 1 {
            for i in best.saturating_sub(stride).max(lo)..=(best + stride).min(hi) {
                let s = score(i, cost);
                if s < cost {
                    cost = s;
                    best = i;
                }
            }
        }
        best
    }
    fn render(&mut self, end: bool) {
        let bpf = self.ch * self.size;
        let hop = (self.rate * 16 / 1000).max(2);
        let overlap = hop / 2;
        let radius = overlap;
        let target = (self.total * 100).div_ceil(self.step as u64);
        let frames = self.input.len() / bpf;
        while self.made < target {
            let center = self.made * self.step as u64 / 100;
            let nominal = (center - self.base) as usize;
            if !end && nominal + radius + hop + overlap > frames {
                break;
            }
            let count = (target - self.made).min(hop as u64) as usize;
            // Short clips can contain less than one synthesis window.
            let take = count.min(frames);
            let next = !end || self.made + (take as u64) < target;
            let keep = if next { overlap.min(frames - take) } else { 0 };
            let max_start = frames - (take + keep).max(self.tail.len() / bpf);
            let hi = (nominal + radius).min(max_start);
            let lo = nominal.saturating_sub(radius).min(hi);
            let at = self.align(lo, nominal.min(hi), hi, bpf);
            let src = &self.input[at * bpf..];
            let mix = take.min(self.tail.len() / bpf);
            let off = self.out.len();
            self.out.extend_from_slice(&src[..take * bpf]);
            let scale = 65536 / mix.max(1) as i64;
            for i in 0..mix {
                let w = (i + 1) as i64 * scale;
                for k in 0..self.ch {
                    let j = i * bpf + k * self.size;
                    let a = sample(&self.tail[j..j + self.size]) as i64;
                    let b = sample(&src[j..j + self.size]) as i64;
                    let v = ((a * (65536 - w) + b * w) / 65536) as i32;
                    self.out[off + j..off + j + self.size]
                        .copy_from_slice(&v.to_le_bytes()[..self.size]);
                }
            }
            self.tail.clear();
            self.tail
                .extend_from_slice(&src[take * bpf..(take + keep) * bpf]);
            self.made += take as u64;
        }
        if !end {
            let first = (self.made * self.step as u64 / 100).saturating_sub(radius as u64);
            let discard = ((first - self.base) as usize).min(frames.saturating_sub(hop + overlap));
            self.input.drain(..discard * bpf);
            self.base += discard as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tone_pitch_duration_and_chunk_invariance() {
        for (hz, width, ch) in [
            (44100usize, 2, 2),
            (48000, 2, 1),
            (96000, 4, 2),
            (192000, 4, 2),
        ] {
            let bpf = width * ch;
            let mut signal = Vec::new();
            for i in 0..hz {
                let x = ((std::f64::consts::TAU * 440.0 * i as f64 / hz as f64).sin()
                    * if width == 4 { 8000003. } else { 31000. }) as i32;
                for v in &[x, -x][..ch] {
                    signal.extend_from_slice(&v.to_le_bytes()[..width]);
                }
            }
            for speed in [50, 75, 90, 100, 110, 125, 150, 200] {
                let mut r = Rate::default();
                let mut all = signal.clone();
                let whole = r
                    .process(&mut all, ch, width, hz as u32, speed, true)
                    .to_vec();
                assert_eq!(whole.len(), (hz * 100).div_ceil(speed) * bpf);
                if speed == 100 {
                    assert_eq!(whole, signal);
                }
                let mut chunks = Vec::new();
                for piece in signal.clone().chunks_mut(317 * bpf) {
                    chunks.extend_from_slice(r.process(piece, ch, width, hz as u32, speed, false));
                    assert!(r.input.len() < hz * bpf / 25);
                }
                chunks.extend_from_slice(r.finish().0);
                assert!(chunks == whole);
                let values = whole
                    .chunks_exact(bpf)
                    .map(|b| {
                        let x = sample(&b[..width]);
                        if ch == 2 {
                            assert_eq!(-x, sample(&b[width..]));
                        }
                        x
                    })
                    .collect::<Vec<_>>();
                let guard = hz / 20;
                let crossings = values[guard..values.len() - guard]
                    .windows(2)
                    .enumerate()
                    .filter(|(_, x)| x[0] <= 0 && x[1] > 0)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                let measured = (crossings.len() - 1) as f64 * hz as f64
                    / (crossings.last().unwrap() - crossings[0]) as f64;
                println!("tempo {hz} {speed}% {measured:.3} Hz");
                assert!((measured - 440.).abs() < 2.);
            }
        }
    }
    #[test]
    fn small_blocks_pause_seek_and_speed_changes() {
        let mut r = Rate::default();
        for n in [1, 3, 129, 448, 779, 1024, 1351, 1536, 2047] {
            for speed in [50, 75, 90, 100, 110, 125, 150, 200] {
                let mut data = vec![0; n * 4];
                let mut out = r.process(&mut data, 2, 2, 48000, speed, false).to_vec();
                out.extend_from_slice(r.finish().0);
                assert_eq!(out.len(), (n * 100).div_ceil(speed) * 4);
                assert!(out.iter().all(|&b| b == 0));
                assert!(r.finish().0.is_empty());
            }
        }
        let mut data = vec![1; 64];
        assert!(r.process(&mut data, 2, 2, 48000, 50, false).is_empty());
        assert_eq!(r.process(&mut data, 2, 2, 48000, 100, false).len(), 192);
        r.process(&mut data, 2, 2, 48000, 75, false);
        r.reset();
        assert_eq!(r.process(&mut data, 2, 2, 48000, 100, false), &[1; 64]);
    }
}
// Only the decoder owns this state. A pause request consumes at most one
// further PCM block so the last sample can reach zero before the writer sleeps.
#[derive(Default)]
pub(super) struct Envelope {
    pub enabled: bool,
    audible: bool,
}
impl Envelope {
    pub(super) fn waiting(&mut self, paused: bool) -> bool {
        if !paused {
            return false;
        }
        if self.enabled && self.audible {
            return false;
        }
        self.audible = false;
        true
    }
    pub(super) fn apply(
        &mut self,
        pcm: &mut [u8],
        size: usize,
        channels: usize,
        rate: u32,
        paused: bool,
    ) {
        if channels == 0 || !matches!(size, 2 | 4) {
            return;
        }
        let stride = channels * size;
        let frames = pcm.len() / stride;
        if frames == 0 {
            return;
        }
        let was_audible = self.audible;
        self.audible = !paused || !self.enabled;
        if !self.enabled || was_audible == self.audible {
            return;
        }
        let n = frames.min((rate as usize * 8 / 1000).max(2));
        let from = if paused { frames - n } else { 0 };
        let window = &mut pcm[from * stride..(from + n) * stride];
        for (i, frame) in window.chunks_exact_mut(stride).enumerate() {
            let numerator = if paused { n - 1 - i } else { i };
            for channel in frame.chunks_exact_mut(size) {
                let v = (sample(channel) as i64 * numerator as i64 / (n - 1).max(1) as i64) as i32;
                channel.copy_from_slice(&v.to_le_bytes()[..size]);
            }
        }
    }
}

#[test]
fn play_pause_ramps_are_stereo_linked_and_stop_at_zero() {
    for size in [2, 4] {
        let peak: i32 = if size == 2 { 32000 } else { 8_300_001 };
        let data = [
            peak.to_le_bytes()[..size].to_vec(),
            (-peak).to_le_bytes()[..size].to_vec(),
        ]
        .concat()
        .repeat(1024);
        let mut envelope = Envelope::default();
        let mut pcm = data.clone();
        envelope.apply(&mut pcm, size, 2, 48000, false);
        assert_eq!(pcm, data);
        assert!(envelope.waiting(true));
        envelope.enabled = true;
        for _ in 0..2 {
            assert!(!envelope.waiting(false));
            let mut pcm = data.clone();
            envelope.apply(&mut pcm, size, 2, 48000, false);
            let levels = |bytes: &[u8]| {
                bytes
                    .chunks_exact(size * 2)
                    .map(|frame| {
                        let left = sample(&frame[..size]);
                        assert_eq!(left, -sample(&frame[size..]));
                        left
                    })
                    .collect::<Vec<_>>()
            };
            let attack = levels(&pcm);
            assert_eq!((attack[0], attack[383]), (0, peak));
            assert!(attack.windows(2).all(|w| w[0] <= w[1]));
            assert!(!envelope.waiting(true));
            pcm.copy_from_slice(&data);
            envelope.apply(&mut pcm, size, 2, 48000, true);
            assert_eq!(levels(&pcm), attack.into_iter().rev().collect::<Vec<_>>());
            assert!(envelope.waiting(true));
            assert!(envelope.waiting(true));
        }
    }
}
