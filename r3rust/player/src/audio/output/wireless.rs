// BlueALSA is dynamically linked on the device. Keep its D-Bus connection
// and file descriptors in the system client, not in the static musl player.
use super::*;
use crate::media::Wireless;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

static ACTIVE: std::sync::Mutex<Option<Wireless>> = std::sync::Mutex::new(None);
pub(crate) fn select(endpoint: Option<Wireless>) {
    *ACTIVE.lock().unwrap() = endpoint;
}
pub(crate) fn endpoint() -> Option<Wireless> {
    ACTIVE.lock().unwrap().clone()
}
pub(crate) fn available() -> bool {
    ACTIVE.lock().unwrap().is_some() || crate::dac::available()
}

// A compact polyphase low pass. Source time, EQ and tempo stay at the
// original rate. Keep phase and the filter history across decoder blocks.
const SCALE: i64 = 1 << 22;
struct Converter {
    src: u32,
    dst: u32,
    channels: usize,
    wide: bool,
    bits: u32,
    phase: u32,
    hist: Vec<[i32;2]>,
    taps: usize,
    index: usize,
    coeff: Vec<Vec<i32>>,
}
impl Converter {
    fn new(src: u32, channels: usize, wide: bool, dst: u32, bits: u32) -> Self {
        // Keep transition bandwidth roughly constant in output Hz. The
        // old 64-tap window spread across 384 kHz leaked ultrasonic content.
        let ratio=src.div_ceil(dst) as usize;
        let taps=if src<=dst {64} else {(ratio * if dst==44100 {72} else {48}).clamp(64,648)};
        let mut coeff = Vec::new();
        if src != dst {
            let cutoff = (dst as f64 / src as f64).min(1.0) * if src>dst && dst==44100 {0.958} else {0.94};
            // Use every distinct fractional position for standard rates (160
            // for 44.1 -> 48 kHz). Bound memory for nonstandard file rates.
            let (mut a, mut b) = (src, dst);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            let phases = (dst / a).min(320) as usize;
            for p in 0..phases {
                let mut row = vec![0.; taps];
                for (i, x) in row.iter_mut().enumerate() {
                    // Oldest tap is n-(taps-1). The output clock advances
                    // from n-taps/2 towards the next sample as phase rises.
                    let t = i as f64 - (taps / 2 - 1) as f64 - p as f64 / phases as f64;
                    let u = t * std::f64::consts::PI;
                    *x = if t == 0. {
                        cutoff
                    } else {
                        (u * cutoff).sin() / u
                    } * (0.5 + 0.5 * (u / (taps / 2) as f64).cos());
                }
                let norm = SCALE as f64 / row.iter().sum::<f64>();
                let mut row:Vec<i32>=row.into_iter().map(|x| (norm*x).round() as i32).collect();
                row[taps/2]+=SCALE as i32-row.iter().sum::<i32>();
                coeff.push(row);
            }
        }
        Self {
            src,
            dst,
            channels,
            wide,
            bits,
            phase: 0,
            taps,
            hist: vec![[0; 2]; 2 * taps],
            index: 0,
            coeff,
        }
    }
    fn reset(&mut self) {
        self.phase = 0;
        self.hist.fill([0; 2]);
    }
    fn block(&mut self, data: &[u8], out: &mut Vec<u8>) {
        out.clear();
        let bytes = if self.wide { 4 } else { 2 };
        let emit = |out: &mut Vec<u8>, v: [i32; 2]| {
            for n in v {
                let n = n.clamp(-8388608, 8388607);
                if self.bits == 16 {
                    out.extend_from_slice(&(((n+128-i32::from(n<0))>>8).min(32767) as i16).to_le_bytes());
                } else {
                    out.extend_from_slice(&(n << 8).to_le_bytes());
                }
            }
        };
        for f in data.chunks_exact(bytes * self.channels) {
            let sample = |n: usize| {
                let b = &f[bytes * n..];
                if self.wide {
                    i32::from_le_bytes(b[..4].try_into().unwrap())
                } else {
                    (i16::from_le_bytes([b[0], b[1]]) as i32) << 8
                }
            };
            let pair = [sample(0), sample(self.channels - 1)];
            if self.src == self.dst {
                emit(out, pair);
                continue;
            }
            self.hist[self.index] = pair;
            self.hist[self.index + self.taps] = pair;
            self.index+=1;
            if self.index==self.taps {self.index=0;}
            while self.phase < self.dst {
                let row = &self.coeff[(self.phase * self.coeff.len() as u32 / self.dst) as usize];
                let (mut l, mut r) = (0i64, 0i64);
                for (&k, x) in row.iter().zip(&self.hist[self.index..self.index + self.taps]) {
                    l += k as i64 * x[0] as i64;
                    r += k as i64 * x[1] as i64;
                }
                emit(out, [((l + SCALE / 2) >> 22) as i32, ((r + SCALE / 2) >> 22) as i32]);
                self.phase += self.src;
            }
            self.phase -= self.dst;
        }
    }
}

pub(in crate::audio) struct Stream {
    path: String,
    child: Option<Child>,
    convert: Converter,
    buffer: Vec<u8>,
    written: usize,
}
impl Stream {
    pub(in crate::audio) fn new(e: Wireless, ch: u32, rate: u32, wide: bool) -> Option<Self> {
        if !(1..=2).contains(&ch) || !(8000..=384000).contains(&rate) {
            return None;
        }
        eprintln!(
            "bt: {} Hz / {} ch -> {} {} Hz / {} bit",
            rate, ch, e.codec, e.rate, e.bits
        );
        Some(Self {
            path: e.path,
            child: None,
            convert: Converter::new(rate, ch as usize, wide, e.rate, e.bits),
            buffer: Vec::new(),
            written: 0,
        })
    }
    fn start(&mut self) -> std::io::Result<()> {
        let mut child = Command::new("/usr/bin/bluealsa-cli")
            .args(["open", &self.path])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let fd = child.stdin.as_ref().unwrap().as_raw_fd();
        let _ = unsafe { libc::fcntl(fd, libc::F_SETPIPE_SZ, 8192) };
        if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            let err = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        self.written = 0;
        self.child = Some(child);
        Ok(())
    }
    pub(in crate::audio) fn send(&mut self, data: &[u8], st: &Shared) -> bool {
        // Temporarily borrow the conversion buffer independently so that
        // a retry can reuse these exact samples without advancing phase.
        let mut buffer = std::mem::take(&mut self.buffer);
        let buf = if !self.convert.wide
            && self.convert.src == self.convert.dst
            && self.convert.channels == 2
            && self.convert.bits == 16
        {
            data
        } else {
            self.convert.block(data, &mut buffer);
            &buffer[..]
        };
        let ok = buf.is_empty() || self.deliver(buf, st);
        self.buffer = buffer;
        ok
    }
    fn deliver(&mut self, buf: &[u8], st: &Shared) -> bool {
        let opening = self.child.is_none();
        if opening { self.written = 0; }
        for attempt in 0..=1 {
            if st.finished.load(Ordering::Acquire) != 0 {
                return false;
            }
            if self.child.is_none() {
                if let Err(err) = self.start() {
                    eprintln!("bt: open: {err}");
                }
            }
            if let Some(child) = self.child.as_mut() {
                if Self::write(child, buf, st, &mut self.written)
                    && (!opening || Self::accepted(child, st))
                {
                    return true;
                }
            }
            // Only retry the initial pipeful, before a client has consumed
            // the stream. Never loop through the queue on output failure.
            if !opening || attempt != 0 || self.written > 8192
                || st.finished.load(Ordering::Acquire) != 0
            {
                break;
            }
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            eprintln!("bt: retry opening PCM once");
            std::thread::sleep(Duration::from_millis(180));
        }
        false
    }
    fn accepted(child: &mut Child, st: &Shared) -> bool {
        // A write to stdin may succeed before the CLI opens the D-Bus PCM.
        let start = Instant::now();
        let fd = child.stdin.as_ref().unwrap().as_raw_fd();
        while start.elapsed() < Duration::from_millis(1500) {
            if st.finished.load(Ordering::Acquire) != 0 {
                return false;
            }
            if let Ok(Some(status)) = child.try_wait() {
                eprintln!("bt: early exit: {status}");
                return false;
            }
            let mut pending = 0i32;
            let rc = unsafe { libc::ioctl(fd, libc::FIONREAD, &mut pending) };
            if rc != 0 || pending == 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        eprintln!("bt: first PCM read timed out");
        false
    }
    fn write(child: &mut Child, buf: &[u8], st: &Shared, written: &mut usize) -> bool {
        let pipe = child.stdin.as_mut().unwrap();
        let mut rest = buf;
        let mut last = Instant::now();
        while !rest.is_empty() {
            if st.finished.load(Ordering::Acquire) != 0 {
                return false;
            }
            match pipe.write(rest) {
                Ok(0) => return false,
                Ok(n) => {
                    rest = &rest[n..];
                    last = Instant::now();
                    *written += n;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && last.elapsed() < Duration::from_millis(1500) =>
                {
                    let mut fd = libc::pollfd {
                        fd: pipe.as_raw_fd(),
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    unsafe {
                        libc::poll(&mut fd, 1, 30);
                    }
                }
                Err(err) => {
                    eprintln!("bt: write after {} bytes: {err}", *written);
                    return false;
                }
            }
        }
        true
    }
    // Keep the transport open across seeks. Reopening while BlueALSA
    // is releasing the same PCM can return EBUSY on the first write.
    pub(in crate::audio) fn seek(&mut self) {
        self.convert.reset();
    }
    pub(in crate::audio) fn stop(&mut self, drain: bool) -> i32 {
        self.convert.reset();
        let Some(mut child) = self.child.take() else {
            return 0;
        };
        // Keep stdin alive until the client terminates. EOF makes the CLI
        // issue a synchronous remote Drain, which can wedge the OEM service
        // if the transport disappears. Wait for local bytes, then allow the
        // codec to consume its last frames, all within a bounded interval.
        let input = child.stdin.take();
        let start = Instant::now();
        if drain {
            if let Some(ref pipe) = input {
                while start.elapsed() < Duration::from_millis(250) {
                    let mut pending = 0i32;
                    let result = unsafe {
                        libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &mut pending)
                    };
                    if result == 0 && pending == 0 {
                        break;
                    }
                    if let Ok(Some(status)) = child.try_wait() {
                        return if status.success() { 0 } else { -1 };
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        use std::os::unix::process::ExitStatusExt;
        let cancelled = child.kill().is_ok();
        let result = child.wait();
        drop(input);
        let ok = result.as_ref().is_ok_and(|s| {
            s.success() || (cancelled && s.signal() == Some(libc::SIGKILL))
        });
        if drain || !ok {
            eprintln!("bt: close {} bytes after {:?}: {:?}", self.written, start.elapsed(), result);
        }
        if cancelled {
            std::thread::sleep(Duration::from_millis(60));
        }
        if ok { 0 } else { -1 }
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.stop(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_phase_tracks_tone() {
        for (src, dst) in [(44100, 48000), (48000, 44100), (88200, 48000), (192000, 48000)] {
            for hz in [1000., 8000., 12000.] {
                let sine = |seconds: f64| 23000. * (std::f64::consts::TAU * hz * seconds).sin();
                let data: Vec<_> = (0..src / 10)
                    .flat_map(|i| (sine(i as f64 / src as f64).round() as i16).to_le_bytes())
                    .collect();
                let mut c = Converter::new(src, 1, false, dst, 16);
                let mut out = vec![];
                c.block(&data, &mut out);
                let (mut signal, mut error) = (0., 0.);
                for (i, f) in out.chunks_exact(4).enumerate().skip(128) {
                    assert_eq!(f[..2], f[2..]);
                    let y = sine(i as f64 / dst as f64 - (c.taps / 2) as f64 / src as f64);
                    let actual = i16::from_le_bytes([f[0], f[1]]) as f64;
                    signal += y * y;
                    error += (actual - y).powi(2);
                }
                let db = 10. * (signal / error).log10();
                eprintln!("{src}->{dst} {hz} Hz: {db:.2} dB");
                assert!(db > 60., "{src}->{dst} {hz} Hz: {db:.2} dB");
            }
        }
    }
    #[test]
    fn blocks_have_no_clock_drift() {
        for (src, dst) in [
            (44100, 48000),
            (192000, 48000),
            (48000, 44100),
            (48000, 48000),
            (96000, 44100),
            (192000, 48000),
            (384000, 44100),
        ] {
            let input = [12345i16.to_le_bytes(), (-12345i16).to_le_bytes()]
                .concat()
                .repeat(src / 10);
            let mut c = Converter::new(src as u32, 2, false, dst, 16);
            let mut buf = Vec::new();
            let mut all = Vec::new();
            for block in input.chunks(413 * 4) {
                c.block(block, &mut buf);
                all.extend_from_slice(&buf);
            }
            assert_eq!(all.len(), (dst / 10 * 4) as usize);
            assert!(all[512..]
                .chunks_exact(4)
                .all(|p| (i16::from_le_bytes([p[0], p[1]]) - 12345).abs() < 12
                    && (i16::from_le_bytes([p[2], p[3]]) + 12345).abs() < 12));
            c.reset();
            c.block(&input, &mut buf);
            assert_eq!(all, buf);
        }
    }
    #[test]
    fn mono_and_wide() {
        let mut buf = Vec::new();
        for bits in [16, 32] {
            let mut c = Converter::new(48000, 1, true, 48000, bits);
            c.block(&(-8388608i32).to_le_bytes(), &mut buf);
            assert_eq!(
                buf,
                if bits == 16 {
                    i16::MIN.to_le_bytes().repeat(2)
                } else {
                    i32::MIN.to_le_bytes().repeat(2)
                }
            );
        }
    }
    #[test]
    fn high_ratio_response() {
        for src in [96000,192000,384000] {
            for dst in [44100,48000] {
                let mut c=Converter::new(src,1,true,dst,32);
                for hz in [20000,26000] {
                    let input:Vec<u8>=(0..src/10).flat_map(|i|
                        ((4000000.*(std::f64::consts::TAU*hz as f64*i as f64/src as f64).sin()).round() as i32).to_le_bytes()).collect();
                    let mut buf=vec![];
                    c.reset();
                    c.block(&input,&mut buf);
                    let tail=&buf[buf.len()/2..];
                    let power=tail.chunks_exact(8).map(|x| {
                        let s=i32::from_le_bytes(x[..4].try_into().unwrap()) as f64 / (4000000.*256.);
                        s*s
                    }).sum::<f64>()*16./tail.len() as f64;
                    let db=10.*power.log10();
                    assert!(if hz==20000 {db.abs()<0.3} else {db < -55.},"{src}->{dst} {hz}Hz {db}dB");
                }
            }
        }
    }

    #[test]
    fn reject_ultrasonic_alias() {
        let mut c = Converter::new(192000, 1, false, 48000, 16);
        let mut buf = vec![];
        c.block(
            &[23000i16.to_le_bytes(), (-23000i16).to_le_bytes()]
                .concat()
                .repeat(1024),
            &mut buf,
        );
        assert!(buf[c.taps..]
            .chunks_exact(2)
            .all(|p| i16::from_le_bytes([p[0], p[1]]).abs() < 30));
    }
}
