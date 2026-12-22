//! Local PCM DAC controls. Only DAC workers and the PCM prefill thread may
//! call ALSA. The UI publishes a compact request and reads its matched result.
use super::board::{DacState, Jacks};
#[cfg(test)]
use crate::services::preferences::Preferences;

#[derive(Clone, Copy)]
pub(crate) struct Settings {
    pub nos: bool,
    pub filter: i32,
    pub limit: i32,
    pub dual_po: bool,
}
use std::sync::{
    atomic::{AtomicU8, Ordering::*},
    Mutex,
};

const NOS: u8 = 8;
const SKIP: u8 = 16;
// r117 requested driver index 2 on first PCM open.
static WANT: AtomicU8 = AtomicU8::new(2);
static DONE: AtomicU8 = AtomicU8::new(255);
static LOCK: Mutex<()> = Mutex::new(());
static PCM_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DUAL_PO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn encode(p: &Settings) -> u8 {
    // A saved DSD transport is only a plan. Board DAC routing is driven by
    // the live audio endpoint, never by the "port" selection in that plan.
    if p.nos {
        NOS
    } else {
        match p.filter {
            n @ 0..=3 => n as u8,
            _ => 0,
        }
    }
}
fn live_request(p:&Settings,external:bool)->u8{if external{SKIP}else{encode(p)}}
pub fn publish(p: &Settings,external:bool) -> bool {
    // A reduced safety limit always overrides any pending ramp.
    LIMIT.store(attenuation(0, p.limit), Release);
    let prefer = p.dual_po;
    let changed = DUAL_PO.swap(prefer, AcqRel) != prefer;
    let v = live_request(p,external);
    if WANT.swap(v, AcqRel) == v {
        return changed;
    }
    if v == SKIP {
        DONE.store(255, Release);
    }
    true
}
pub fn status() -> DacState {
    let v = WANT.load(Acquire);
    let d = DONE.load(Acquire);
    state_for(v, d, PCM_ACTIVE.load(Acquire))
}
fn state_for(v: u8, d: u8, active: bool) -> DacState {
    if v == SKIP {
        DacState::External
    } else if !active {
        DacState::Idle
    } else if d & 31 != v {
        DacState::Waiting
    } else {
        match d >> 5 {
            0 => DacState::Matched,
            1 => DacState::Sent,
            2 => DacState::Failed,
            _ => DacState::Unreadable,
        }
    }
}

// CS43198 DS1156F2 PCM Filter Option. Original codec_cs43198_dual
// writes (filter << 6)|2 or 0x22. Its mixer getters are dummy functions.
// Only send the 4-byte register address preamble + combined 1-byte READ.
// No bus scan, register data writes, force-binding or raw register writes.
#[repr(C)]
struct Message {
    addr: u16,
    flags: u16,
    len: u16,
    data: *mut u8,
}
#[repr(C)]
struct Transfer {
    msgs: *mut Message,
    count: u32,
}

fn read_pair() -> std::io::Result<[u8; 2]> { read_pcm(0) }
fn read_pcm(offset: u8) -> std::io::Result<[u8; 2]> {
    assert!(offset <= 3);
    use std::{fs::OpenOptions, os::fd::AsRawFd};
    let bus = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/i2c-3")?;
    let mut out = [0u8; 2];
    for (byte, addr) in out.iter_mut().zip([0x30, 0x33]) {
        let mut map = [9u8, 0, offset, 0];
        let mut msgs = [
            Message {
                addr,
                flags: 0,
                len: 4,
                data: map.as_mut_ptr(),
            },
            Message {
                addr,
                flags: 1,
                len: 1,
                data: byte,
            },
        ];
        let mut tx = Transfer {
            msgs: msgs.as_mut_ptr(),
            count: 2,
        };
        // I2C_RDWR. Both buffers and the C descriptors live through ioctl.
        let rc = unsafe { libc::ioctl(bus.as_raw_fd(), 0x0707 as _, &mut tx) };
        if rc < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if rc != 2 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        }
    }
    Ok(out)
}

fn expected(v: u8) -> u8 {
    if v == NOS {
        0x22
    } else {
        (v << 6) | 2
    }
}
fn matches_pair(v: u8, pair: [u8; 2]) -> bool {
    pair == [expected(v); 2]
}

#[derive(Copy, Clone)]
enum Control {
    Nos,
    Filter,
    Port, PortOff, Left, Right,
    PhonesLeft(u8), PhonesRight(u8),
}
impl Control {
    fn name(self) -> &'static std::ffi::CStr {
        match self {
            Self::Nos => c"NOS_EN",
            Self::Filter => c"Digital Filter",
            Self::Port | Self::PortOff => c"Output Port Switch",
            Self::Left | Self::PhonesLeft(_) => c"Left Playback Volume",
            Self::Right | Self::PhonesRight(_) => c"Right Playback Volume",
        }
    }
    fn accepts(self, v: u8) -> bool {
        match self {
            Self::Nos => v <= 1,
            Self::Filter => v < 4,
            Self::Left | Self::Right => matches!(v, LO | PO | HIGH | SILENT),
            Self::PhonesLeft(base) | Self::PhonesRight(base) => matches!(base,PO|HIGH) && v>=base,
            Self::Port => matches!(v, 1 | 2 | 3 | 7),
            Self::PortOff => v == 0,
        }
    }
}

fn program(
    v: u8,
    previous: Option<u8>,
    mut set: impl FnMut(Control, u8) -> Result<i32, i32>,
) -> Result<(), i32> {
    if v == NOS {
        set(Control::Nos, 1)?;
    } else {
        // In NOS the driver caches a new filter for its next NOS-off.
        // Do not repeat the driver's 150 ms NOS transition on each track.
        set(Control::Filter, v)?;
        if !matches!(previous, Some(0..=3)) {
            set(Control::Nos, 0)?;
        }
    }
    Ok(())
}

fn tune_locked(v: u8, force: bool) {
    let last = DONE.load(Acquire);
    if v == SKIP || (!force && last == v) {
        return;
    }
    let mut pair = read_pair().ok();
    if last == v && pair.is_some_and(|p| matches_pair(v, p)) {
        eprintln!("dac: confirmed request={v} R/L={pair:02x?}");
        return;
    }
    let prior = pair.and_then(|p| {
        if p[0] == p[1] && [2, 66, 130, 194].contains(&p[0]) && last < 4 {
            Some(p[0] >> 6)
        } else {
            None
        }
    });
    let write = program(v, prior, mixer);
    let tag = if let Err(rc) = write {
        eprintln!("dac: ALSA failed rc={rc}");
        64
    } else {
        pair = read_pair().ok();
        if !pair.is_some_and(|p| matches_pair(v, p)) {
            std::thread::sleep(std::time::Duration::from_millis(8));
            pair = read_pair().ok();
        }
        match pair {
            Some(p) if matches_pair(v, p) => 0,
            Some(_) => 32,
            None => 96,
        }
    };
    eprintln!(
        "dac: request={v} expect={:02x} R/L={pair:02x?} status={tag}",
        expected(v)
    );
    DONE.store(v | tag, Release);
}

// Original hiby_player maps headset to 2, balanced to 3. Never select either
// line-out value (1,7) from a socket event or an old saved profile.
fn port(j: Jacks, prefer_po: bool) -> Option<u8> {
    match j {
        Jacks::Both if prefer_po => Some(2),
        Jacks::Phones => Some(2),
        Jacks::Balanced | Jacks::Both => Some(3),
        _ => None,
    }
}
fn sense() -> Jacks {
    Jacks::detect(
        crate::read_i64("/sys/class/switch/headset/state"),
        crate::read_i64("/sys/class/switch/balance/state"),
    )
}
// Publish socket, failure, line mode, selected physical jack and attachment
// generation together. A stale confirmation must never arm a new plug.
use crate::media::{Command, PlaybackApi};
use std::sync::{atomic::AtomicU32, OnceLock, Weak};
static SOCKET: AtomicU32 = AtomicU32::new(0);
static PLAYER: OnceLock<Weak<dyn PlaybackApi>> = OnceLock::new();
pub fn attach(player: Weak<dyn PlaybackApi>) {
    let _ = PLAYER.set(player);
}
fn unpack(state: u32) -> (Jacks, bool, bool, u32) {
    (
        match state & 7 {
            1 => Jacks::Empty,
            2 => Jacks::Phones,
            3 => Jacks::Balanced,
            4 => Jacks::Both,
            _ => Jacks::Unknown,
        },
        state & 8 != 0,
        state & 16 != 0,
        state >> 8,
    )
}
pub fn socket() -> (Jacks, bool, bool, u32) {
    unpack(SOCKET.load(Acquire))
}
fn line_port(j: Jacks) -> Option<u8> {
    match j {
        Jacks::Phones => Some(1),
        Jacks::Balanced => Some(7),
        _ => None,
    }
}
fn removed(old: Jacks, prefer_po: bool, j: Jacks) -> bool {
    match port(old, prefer_po) {
        Some(2) => !matches!(j, Jacks::Phones | Jacks::Both),
        Some(3) => !matches!(j, Jacks::Balanced | Jacks::Both),
        _ => false,
    }
}
fn permit_line(j: Jacks, generation: u32, confirmed: u32, playing: bool) -> bool {
    !playing && generation == confirmed && line_port(j).is_some()
}
fn set_route(p: u8) -> bool {
    let result = mixer(Control::Port, p);
    eprintln!("route: request={p} read={result:?}");
    result == Ok(p.into())
}

// OEM 1.6: both line IDs (1 and 512) use HDB[LO_VOLUME_INDEX=100].
// The mixer takes attenuation codes, not percentages. Keep PO software gain
// independent. Only the decoder may raise the level, before feeding a fresh ring.
const LO:u8 = 0;
// HW LDB/HDB values at index 72 differ by 24 half-dB steps. Keep
// r121's PO curve unchanged and switch only before a new PCM prefill.
const PO:u8 = 52;
const HIGH:u8=28;
static HIGH_ON:AtomicU32=AtomicU32::new(u32::MAX);
pub fn request_gain(epoch:Option<u32>){HIGH_ON.store(epoch.unwrap_or(u32::MAX),Release);}
pub fn applied_gain()->Option<bool>{
    match LEVEL.load(Acquire){HIGH=>Some(true), PO=>Some(false), _=>None}
}
fn level_for(j:Jacks,line:bool,serial:u32,armed:u32)->u8{
    if line { LO }
    else if serial==armed && matches!(j,Jacks::Phones|Jacks::Balanced){HIGH}
    else { PO }
}
const SILENT:u8 = 255;
static LIMIT: AtomicU8 = AtomicU8::new(0);
static LEVEL:AtomicU8=AtomicU8::new(SILENT);

fn set_level(v:u8)->bool {
    let l=mixer(Control::Left,v);
    let r=mixer(Control::Right,v);
    let a=read_pcm(1).ok();
    let b=read_pcm(2).ok();
    eprintln!("dac: attenuation={v} A={a:?} B={b:?}");
    l.is_ok() && r.is_ok() && a==Some([v;2]) && b==Some([v;2])
}
fn software(level:u8, phones:i32)->i32 {
    match level { LO=>100, PO|HIGH=>phones, _=>0 }
}
pub fn gain(phones:i32)->i32 { software(LEVEL.load(Acquire),phones) }

// Session ownership starts only on a fresh ring. Never reinterpret queued
// unity PCM as software-attenuated samples after a jack or gain change.
static HARDWARE: std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
use std::sync::{Arc, atomic::AtomicI32};
use std::time::{Duration, Instant};

struct VolumeRamp {
    base: u8,
    serial: u32,
    applied: u8,
    soft_ramp: bool,
    next: Instant,
}

// One slot per PCM session, never a FIFO of obsolete slider positions.
// -1 retires the worker; changing the slot also wakes a timed ramp wait.
const RETIRED: i32 = -1;
pub struct HeadphoneVolume {
    base: u8,
    initial: Option<VolumeRamp>,
    requested: Arc<AtomicI32>,
    worker: Option<std::thread::JoinHandle<()>>,
}

fn attenuation(base:u8, percent:i32)->u8 {
    if percent<=0 { return SILENT; }
    // Half-dB steps, rounded towards the quieter side of the existing curve.
    let steps=(-40.0*(percent.min(100) as f64/100.).log10()).ceil() as u8;
    base.saturating_add(steps)
}
// PCM_SZC is either immediate (reject), zero-cross only, or a chip ramp.
// 0x90 on the R3 is zero-cross only. Slew small changes both ways.
// Mute, large cuts and a lowered safety ceiling bypass the down ramp.
fn ramp_mode(pair:[u8;2])->Option<bool> {
    if pair.iter().any(|v|v&0x30==0) {return None;}
    Some(pair.iter().all(|v|v&0x20!=0))
}
fn next_code(base:u8,applied:u8,target:u8,soft_ramp:bool)->u8 {
    if soft_ramp || target==SILENT {return target;}
    if applied<=target {
        return if target-applied>8 {target} else {applied.saturating_add(1).min(target)};
    }
    if applied==SILENT {return attenuation(base,1).max(target);}
    applied.saturating_sub(1).max(target)
}
impl VolumeRamp {
    // Called only for initial prefill or on the dedicated control worker.
    // Recheck ownership and the latest target AFTER waiting for the bus.
    fn commit(&mut self, requested: &AtomicI32, volume: i32, target: u8) -> bool {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !HARDWARE.load(Acquire) || LEVEL.load(Acquire) != self.base {
            return false;
        }
        if requested.load(Acquire) != volume { return true; }
        let start = Instant::now();
        let (j, failed, line, serial) = socket();
        if failed || line || serial != self.serial || j != sense()
            || mixer(Control::PhonesLeft(self.base), target).is_err()
            || mixer(Control::PhonesRight(self.base), target).is_err()
            || read_pcm(1).ok() != Some([target; 2])
            || read_pcm(2).ok() != Some([target; 2]) || j != sense()
        {
            HARDWARE.store(false, Release);
            LEVEL.store(SILENT, Release);
            set_level(SILENT);
            eprintln!("dac: volume verification failed, muted");
            return false;
        }
        self.applied = target;
        self.next = start + Duration::from_millis(8);
        true
    }

    fn run(mut self, requested: Arc<AtomicI32>, trace: bool) {
        // A thread created during recovery must not inherit a boosted PCM nice.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 0); }
        let mut last = RETIRED;
        let mut goal = self.applied;
        loop {
            let volume = requested.load(Acquire);
            if volume == RETIRED { return; }
            if volume != last {
                goal = attenuation(self.base, volume);
                last = volume;
            }
            let ceiling = self.base.saturating_add(LIMIT.load(Acquire));
            let target = goal.max(ceiling);
            if target == self.applied {
                std::thread::park();
                continue;
            }
            let code = next_code(self.base, self.applied, target, self.soft_ramp).max(ceiling);
            if !self.soft_ramp && self.applied >= ceiling && target != SILENT
                && target.saturating_sub(self.applied) <= 8 {
                let wait = self.next.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    std::thread::park_timeout(wait);
                    continue;
                }
            }
            if !self.commit(&requested, volume, code) { return; }
            if trace && self.applied == code {
                eprintln!("dac: verified volume={volume} attenuation={code} base={}", self.base);
            }
        }
    }
}

impl HeadphoneVolume {
    pub fn start() -> Option<Self> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (j, failed, line, serial) = socket();
        let base = LEVEL.load(Acquire);
        if failed || line || !matches!(base, PO|HIGH) || !matches!(j, Jacks::Phones|Jacks::Balanced)
            || j != sense() { return None; }
        let ramp = read_pcm(3).ok();
        eprintln!("dac: ramp={ramp:02x?}");
        let soft_ramp = ramp_mode(ramp?)?;
        HARDWARE.store(true, Release);
        Some(Self {
            base, requested: Arc::new(AtomicI32::new(RETIRED)), worker: None,
            initial: Some(VolumeRamp { base, serial, applied: base, soft_ramp, next: Instant::now() }),
        })
    }

    pub fn apply(&mut self, volume: i32) -> Option<i32> {
        if !HARDWARE.load(Acquire) || LEVEL.load(Acquire) != self.base { return None; }
        let volume = volume.clamp(0, 100);
        if let Some(mut ramp) = self.initial.take() {
            // Never queue unity PCM until BOTH chips match the first level.
            self.requested.store(volume, Release);
            let code = attenuation(self.base, volume);
            if !ramp.commit(&self.requested, volume, code) { return None; }
            eprintln!("dac: verified volume={volume} attenuation={code} base={}", self.base);
            let slot = self.requested.clone();
            let trace = std::env::var_os("R3_PCM_SILENT_TEST").is_some();
            let handle = std::thread::Builder::new().name("dac-volume".into())
                .spawn(move || ramp.run(slot, trace)).ok()?;
            self.worker = Some(handle);
        } else if self.requested.load(Relaxed) != volume {
            self.requested.store(volume, Release);
            self.worker.as_ref()?.thread().unpark();
        }
        Some(if volume == 0 { 0 } else { 100 })
    }
}

impl Drop for HeadphoneVolume {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.requested.store(RETIRED, Release);
            worker.thread().unpark();
            // No DAC lock held here. A new prefill may not outlive an old write.
            let _ = worker.join();
        }
    }
}

fn park_locked() {
    HARDWARE.store(false,Release);
    if matches!(LEVEL.swap(SILENT,AcqRel),LO|HIGH) && !set_level(PO) { set_level(SILENT); }
}
pub fn parked(){
    let _guard=LOCK.lock().unwrap_or_else(|e|e.into_inner());
    park_locked();
}
pub fn available() -> bool {
    let (j, failed, _, _) = socket();
    !failed && port(j, false).is_some()
}
// Stock 1.6 codec_board_ot_put skips equal port numbers. After mem the
// cached port may still read 3 with HBC3000 unpowered. Before opening PCM,
// use the board's OFF path once, then allow only the sensed headphone path.
// Never write raw GPIO, fall back to line-out or skip the prefill checks.
fn reconnect_phones(
    expected: Jacks, detect: impl Fn() -> Jacks,
    off: impl FnOnce() -> Result<i32, i32>, connect: impl FnOnce(Jacks) -> bool,
) -> bool {
    port(expected, false).is_some() && detect() == expected
        && off() == Ok(0) && detect() == expected
        && connect(expected) && detect() == expected
}

pub(crate) fn prepare_board() -> bool {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if PCM_ACTIVE.load(Acquire) || HARDWARE.load(Acquire) || LEVEL.load(Acquire) != SILENT {
        return false;
    }
    // Audio-only diagnostics have no socket polling worker.
    if socket().0 == Jacks::Unknown && !route_locked(sense()) {
        return false;
    }
    let (j, failed, _, _) = socket();
    if failed || sense() != j { return false; }
    // Leave the normal missing-headphone error to begin_audio.
    if port(j, false).is_none() { return true; }
    if read_pair().is_ok() { return true; }
    std::thread::sleep(Duration::from_millis(8));
    if read_pair().is_ok() { return true; }

    request_gain(None);
    DONE.store(255, Release);
    let ok = reconnect_phones(j, sense, || mixer(Control::PortOff, 0),
        |jack| route_mode(jack, Some(false)));
    eprintln!("dac: board reconnect {j:?} ok={ok}");
    if !ok { SOCKET.fetch_or(8, AcqRel); }
    ok
}

pub fn begin_audio()->bool{
    let _guard=LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let (j,failed,line,serial)=socket();
    let now=sense();
    if failed || now!=j {
        route_locked(now);
        return false;
    }
    if port(j, false).is_none() {return false;}
    let v=level_for(j,line,serial,HIGH_ON.load(Acquire));
    let route_ok=!line || line_port(j).is_some_and(|p|set_route(p) && sense()==j);
    if route_ok && set_level(v) && (v==PO || sense()==j) {
        LEVEL.store(v,Release);
        return true;
    }
    LEVEL.store(SILENT,Release);
    set_level(SILENT);
    route_mode(sense(),Some(false));
    SOCKET.fetch_or(8,AcqRel);
    false
}

fn route_locked(j: Jacks) -> bool {
    route_mode(j, None)
}
fn route_mode(j: Jacks, explicit: Option<bool>) -> bool {
    let previous = SOCKET.load(Acquire);
    let (old, _, was_line, generation) = unpack(previous);
    let changed = j != old;
    let prefer = DUAL_PO.load(Acquire);
    let hardware_cut=changed && HARDWARE.swap(false,AcqRel);
    let high_cut=hardware_cut || (changed && LEVEL.load(Acquire)==HIGH);
    if changed || explicit==Some(true){request_gain(None);}
    if changed && crate::audio::wireless::endpoint().is_none() && (was_line || high_cut || removed(old, previous & 32 != 0, j)) {
        if let Some(api) = PLAYER.get().and_then(Weak::upgrade) {
            api.submit(Command::Pause);
            eprintln!("route: detached {old:?} -> {j:?}, pause");
        }
    }
    let mut line = explicit.unwrap_or(was_line) && !changed && line_port(j).is_some();
    let code = match j {
        Jacks::Unknown => 0,
        Jacks::Empty => 1,
        Jacks::Phones => 2,
        Jacks::Balanced => 3,
        Jacks::Both => 4,
    };
    // On detachment a ring may still contain full-scale line samples. Mute
    // both chips before re-routing and stay muted until a new prefill.
    let cutting=(high_cut || (was_line && !line)) &&
        matches!(LEVEL.swap(SILENT,AcqRel),LO|HIGH|PO);
    let mut ok = !cutting || set_level(SILENT);
    if line {
        ok = set_route(line_port(j).unwrap()) && sense() == j;
        if !ok {
            line = false;
        }
    }
    if !line && (!cutting || ok) {
        // A line session is revoked even if the last connector disappears.
        let target = port(j, prefer).or_else(|| if was_line { port(old, false) } else { None });
        if let Some(p) = target {
            ok = set_route(p) && ok;
        }
    }
    let serial = generation.wrapping_add(u32::from(changed)) & 0xffffff;
    SOCKET.store(
        (serial << 8)
            | code
            | if ok { 0 } else { 8 }
            | if line { 16 } else { 0 }
            | if prefer { 32 } else { 0 },
        Release,
    );
    ok
}
pub fn choose_line(enabled: bool, confirmed: u32, state: &crate::media::SharedState) {
    // UI reaches pause before the final DMA period. Wait on the control
    // worker without holding LOCK, then re-check playback and plug identity.
    for _ in 0..50 {
        if state.is_playing() || LEVEL.load(Acquire)==SILENT {break;}
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let j = sense();
    let (old, failed, _, serial) = socket();
    if LEVEL.load(Acquire)!=SILENT || state.is_playing() {
        eprintln!("route: wait for PCM to stop before switching");
        return;
    }
    if enabled && (failed || old != j || !permit_line(j, serial, confirmed, state.is_playing())) {
        return;
    }
    if route_mode(j, Some(enabled)) && PCM_ACTIVE.load(Acquire) {
        tune_locked(WANT.load(Acquire), true);
    }
}
pub fn apply(opened: bool) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if opened || socket().0 == Jacks::Both {
        route_locked(sense());
    }
    if opened || PCM_ACTIVE.load(Acquire) {
        tune_locked(WANT.load(Acquire), opened);
    }
    if opened {
        PCM_ACTIVE.store(true, Release);
    }
}
pub fn closing() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    park_locked();
    PCM_ACTIVE.store(false, Release);
}
pub fn poll_socket() {
    let (old, failed, _, _) = socket();
    let j = sense();
    if j == old && !failed {
        return;
    }
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if sense() != j {
        return;
    }
    if route_locked(j) && port(j, false).is_some() && PCM_ACTIVE.load(Acquire) {
        tune_locked(WANT.load(Acquire), true);
    }
}

// Use only named MIXER controls. The port returns a real value. Filter and
// NOS return status only and are verified via the two chips above.
fn mixer(control: Control, value: u8) -> Result<i32, i32> {
    if !control.accepts(value) {
        return Err(-libc::EINVAL);
    }
    use std::ffi::{c_char, c_int, c_long, c_void};
    type Ptr = *mut c_void;
    extern "C" {
        fn snd_ctl_open(p: *mut Ptr, name: *const c_char, mode: c_int) -> c_int;
        fn snd_ctl_close(p: Ptr) -> c_int;
        fn snd_ctl_elem_value_malloc(p: *mut Ptr) -> c_int;
        fn snd_ctl_elem_value_free(p: Ptr);
        fn snd_ctl_elem_value_set_interface(p: Ptr, i: c_int);
        fn snd_ctl_elem_value_set_name(p: Ptr, name: *const c_char);
        fn snd_ctl_elem_value_set_integer(p: Ptr, i: u32, v: c_long);
        fn snd_ctl_elem_value_get_integer(p: Ptr, i: u32) -> c_long;
        fn snd_ctl_elem_write(c: Ptr, p: Ptr) -> c_int;
        fn snd_ctl_elem_read(c: Ptr, p: Ptr) -> c_int;
    }
    fn check(rc: i32) -> Result<(), i32> {
        if rc < 0 {
            Err(rc)
        } else {
            Ok(())
        }
    }
    struct Ctl(Ptr);
    impl Drop for Ctl {
        fn drop(&mut self) {
            unsafe {
                snd_ctl_close(self.0);
            }
        }
    }
    struct Elem(Ptr);
    impl Drop for Elem {
        fn drop(&mut self) {
            unsafe {
                snd_ctl_elem_value_free(self.0);
            }
        }
    }
    let name = control.name();
    unsafe {
        let mut c = std::ptr::null_mut();
        check(snd_ctl_open(&mut c, c"hw:0".as_ptr(), 0))?;
        let card = Ctl(c);
        let elem = || -> Result<Elem, i32> {
            let mut p = std::ptr::null_mut();
            check(snd_ctl_elem_value_malloc(&mut p))?;
            snd_ctl_elem_value_set_interface(p, 2); // SND_CTL_ELEM_IFACE_MIXER
            snd_ctl_elem_value_set_name(p, name.as_ptr());
            Ok(Elem(p))
        };
        let data = elem()?;
        check(snd_ctl_elem_read(card.0, data.0))?;
        snd_ctl_elem_value_set_integer(data.0, 0, value.into());
        check(snd_ctl_elem_write(card.0, data.0))?;
        if !matches!(control, Control::Port | Control::PortOff) {
            return Ok(0);
        }
        let out = elem()?;
        check(snd_ctl_elem_read(card.0, out.0))?;
        let result = snd_ctl_elem_value_get_integer(out.0, 0) as i32;
        eprintln!("dac: {:?} write={} read={}", name, value, result);
        Ok(result)
    }
}

// Explicit board diagnostic. Requires a running, identically configured pair.
// No port/volume controls, no PCM ownership or persistent settings changes.
#[cfg(target_arch = "mips")]
pub fn selftest() -> bool {
    let Ok(current) = read_pair() else {
        return false;
    };
    let Some(original) = (0..4).find(|&v| matches_pair(v, current)) else {
        return false;
    };
    let mut ok = true;
    for v in [0, 1, 2, 3, NOS, 3, original] {
        tune_locked(v, true);
        ok &= DONE.load(Acquire) == v;
    }
    let restored = read_pair().ok() == Some(current);
    eprintln!("dac: selftest restored={restored} passed={ok}");
    ok && restored
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_alias_migrates_and_ordinary_presets_round_trip() {
        for v in 0..=4 {
            let p = Preferences::decode(&format!("prefs1\nfilter={v}\n")).unwrap();
            let target = if v == 4 { 0 } else { v };
            assert_eq!(p.get("filter"), target);
            assert_eq!(i32::from(encode(&p.dac_settings())), target);
        }
    }
    #[test]
    fn no_chip_status_is_claimed_until_pcm_started() {
        for result in [2, 34, 66, 98, 255] {
            assert_eq!(state_for(2, result, false), DacState::Idle);
        }
        assert_eq!(state_for(2, 2, true), DacState::Matched);
        assert_eq!(state_for(2, 34, true), DacState::Sent);
        assert_eq!(state_for(NOS, 2, true), DacState::Waiting);
        assert_eq!(state_for(SKIP, 2, false), DacState::External);
    }
    #[test]
    fn unplug_pauses_only_the_active_side_and_never_on_insertion() {
        use Jacks::*;
        for from in [Phones, Balanced, Both] {
            assert!(removed(from, false, Empty));
            assert!(!removed(from, false, Both));
        }
        assert!(!removed(Empty, false, Phones));
        assert!(!removed(Unknown, false, Empty));
        assert!(removed(Both, false, Phones));
        assert!(!removed(Both, false, Balanced));
        assert!(removed(Both, true, Balanced));
        assert!(!removed(Both, true, Phones));
    }
    #[test]
    fn line_only_with_a_single_confirmed_socket_and_paused_player() {
        assert_eq!(line_port(Jacks::Phones), Some(1));
        assert_eq!(line_port(Jacks::Balanced), Some(7));
        for j in [Jacks::Both, Jacks::Empty, Jacks::Unknown] {
            assert!(!permit_line(j, 3, 3, false))
        }
        for j in [Jacks::Phones, Jacks::Balanced] {
            assert!(permit_line(j, 3, 3, false));
            assert!(!permit_line(j, 4, 3, false));
            assert!(!permit_line(j, 3, 3, true));
        }
    }
    #[test]
    fn port_only_follows_detected_headphones() {
        for (j, p) in [
            (Jacks::Empty, None),
            (Jacks::Unknown, None),
            (Jacks::Phones, Some(2)),
            (Jacks::Balanced, Some(3)),
            (Jacks::Both, Some(3)),
        ] {
            assert_eq!(port(j, false), p);
            assert_eq!(port(j, true), if j == Jacks::Both { Some(2) } else { p });
        }
        for n in 0..=7 {
            assert_eq!(Control::Port.accepts(n), matches!(n, 1 | 2 | 3 | 7));
        }
    }
    #[test]
    fn wake_requires_an_observed_off_before_reselecting_phones() {
        use std::cell::Cell;
        for n in 0..=255 { assert_eq!(Control::PortOff.accepts(n), n == 0); }
        for jack in [Jacks::Phones, Jacks::Balanced, Jacks::Both] {
            let step = Cell::new(0);
            assert!(reconnect_phones(jack, || jack,
                || { assert_eq!(step.replace(1), 0); Ok(0) },
                |j| { assert_eq!(j, jack); assert_eq!(step.replace(2), 1); true }));
            assert_eq!(step.get(), 2);
            for bad in [Ok(3), Err(-5)] {
                assert!(!reconnect_phones(jack, || jack, || bad, |_| panic!("unverified off")));
            }
            assert!(!reconnect_phones(jack, || jack, || Ok(0), |_| false));
        }
    }
    #[test]
    fn wake_rejects_changed_or_missing_jacks_even_during_reconnect() {
        use std::cell::Cell;
        for j in [Jacks::Unknown, Jacks::Empty] {
            assert!(!reconnect_phones(j, || j, || panic!("no jack"), |_| unreachable!()));
        }
        let sensed = Cell::new(Jacks::Balanced);
        assert!(!reconnect_phones(Jacks::Balanced, || sensed.get(),
            || { sensed.set(Jacks::Phones); Ok(0) }, |_| panic!("different jack")));
        assert!(!reconnect_phones(Jacks::Phones, || sensed.get(),
            || Ok(0), |_| { sensed.set(Jacks::Empty); true }));
    }
    #[test]
    fn high_gain_is_scoped_to_one_confirmed_headphone_and_never_lo(){
        for j in [Jacks::Phones,Jacks::Balanced]{
            assert_eq!(level_for(j,false,3,3),28);
            assert_eq!(level_for(j,true,3,3),0);
            assert_eq!(level_for(j,false,4,3),52);
        }
        for j in [Jacks::Empty,Jacks::Both,Jacks::Unknown]{
            assert_eq!(level_for(j,false,3,3),52);
        }
        assert_eq!(software(HIGH,15),15);
    }
    #[test]
    fn zero_cross_slews_both_ways_and_preempts_for_large_cuts() {
        for base in [PO, HIGH] {
            for delta in 1..=8 {
                let mut code = base;
                for i in 1..=delta {
                    code = next_code(base, code, base+delta, false);
                    assert_eq!(code, base+i);
                }
                for i in (0..delta).rev() {
                    code = next_code(base, code, base, false);
                    assert_eq!(code, base+i);
                }
            }
            assert_eq!(next_code(base, base, base+9, false), base+9);
            assert_eq!(next_code(base, base, SILENT, false), SILENT);
        }
    }
    #[test]
    fn hardware_curve_never_exceeds_software_limit() {
        assert_eq!(ramp_mode([0x20,0x30]),Some(true));
        assert_eq!(ramp_mode([0x90,0x90]),Some(false));
        assert_eq!(ramp_mode([0,0x30]),None);
        assert_eq!(next_code(PO,113,108,false),112);
        assert_eq!(next_code(PO,113,108,true),108);
        assert_eq!(next_code(PO,108,113,false),109);
        assert_eq!(next_code(PO,108,SILENT,false),SILENT);
        assert_eq!(next_code(PO,SILENT,PO,false),PO+80);
        for base in [PO,HIGH] {
            assert_eq!(attenuation(base,0),SILENT);
            assert_eq!(attenuation(base,100),base);
            assert!(!Control::PhonesLeft(base).accepts(base-1));
            assert!(!Control::PhonesRight(LO).accepts(SILENT));
            for v in 1..=100 {
                let code=attenuation(base,v);
                assert!(Control::PhonesRight(base).accepts(code));
                let actual=10_f64.powf((base as f64-code as f64)/40.);
                let ratio=actual*100./v as f64;
                assert!((0.944..=1.000001).contains(&ratio));
            }
        }
    }
    #[test]
    fn fixed_line_does_not_depend_on_saved_phones_volume(){
        for (j,id) in [(Jacks::Phones,1),(Jacks::Balanced,7)]{
            assert_eq!(line_port(j),Some(id));
            for value in 0..=100 {
                assert_eq!(software(LO,value),100);
                assert_eq!(software(PO,value),value);
                assert_eq!(software(SILENT,value),0);
            }
        }
        for n in 0..=255 {
            for c in [Control::Left,Control::Right] {
                assert_eq!(c.accepts(n),matches!(n,0|28|52|255));
            }
        }
    }
    #[test]
    fn filter_requires_both_chips_and_exact_value() {
        for (v, x) in [(0, 2), (1, 0x42), (2, 0x82), (3, 0xc2), (NOS, 0x22)] {
            assert!(matches_pair(v, [x, x]));
            assert!(!matches_pair(v, [x, x ^ 64]));
            assert!(!matches_pair(v, [0, 0]));
        }
        assert!(!Control::Filter.accepts(4));
        assert!(!Control::Nos.accepts(2));
    }
    #[test]
    fn nos_and_migration_restore_without_activating_external_profiles() {
        let mut p = Preferences::default();
        assert_eq!(encode(&p.dac_settings()), 2);
        p.set("filter", 4);
        assert_eq!(encode(&p.dac_settings()), 0);
        p.set("filter", 3);
        p.set("nos", 1);
        assert_eq!(encode(&p.dac_settings()), NOS);
        let mut log = Vec::new();
        for v in [NOS, 3] {
            program(v, None, |c, n| {
                log.push((c.name(), n));
                Ok(0)
            })
            .unwrap()
        }
        assert_eq!(
            log,
            [(c"NOS_EN", 1), (c"Digital Filter", 3), (c"NOS_EN", 0)]
        );
        p.set("nos", 0);
        assert_eq!(encode(&p.dac_settings()), 3);
        for n in 3..=5 {
            p.set("port", n);
            assert_eq!(live_request(&p.dac_settings(),false),3);
            assert_eq!(live_request(&p.dac_settings(),true),SKIP);
            p.set("nos",1);
            assert_eq!(live_request(&p.dac_settings(),false),NOS);
            assert_eq!(live_request(&p.dac_settings(),true),SKIP);
            p.set("nos",0);
        }
    }
    #[test]
    fn changing_normal_filter_has_no_nos_delay() {
        let mut log = Vec::new();
        program(2, Some(1), |c, n| {
            log.push((c.name(), n));
            Ok(0)
        })
        .unwrap();
        assert_eq!(log, [(c"Digital Filter", 2)]);
        assert_eq!(
            program(3, None, |ctrl, _| {
                assert!(matches!(ctrl, Control::Filter));
                Err(-5)
            }),
            Err(-5)
        );
    }
}
