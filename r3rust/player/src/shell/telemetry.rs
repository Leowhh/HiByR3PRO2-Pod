//! Optional task and cache diagnostics. No worker, path or clock is installed
//! without an explicit request. No per-event printing or waiting on the UI.
use std::io::{self, Write};
use std::sync::{OnceLock, atomic::{AtomicBool, AtomicUsize, Ordering}};

const CAPACITY: usize = 16_384;
const SEALED: usize = CAPACITY + 1;
static RECORDER: OnceLock<Recorder> = OnceLock::new();

// Lookup counters are exported once. Recording a row on every glyph hit
// would fill the entire event buffer in the first few seconds.
#[derive(Clone, Copy)]
pub(crate) enum Cache {
    Glyphs, RowText, SongRows, CoverKeys, Thumbs, PlayerArt, LastFrames, SongOrder,
}

const CACHES: &[(Cache, &str)] = &[
    (Cache::Glyphs, "glyphs"), (Cache::RowText, "row_text"),
    (Cache::SongRows, "song_rows"), (Cache::CoverKeys, "cover_keys"),
    (Cache::Thumbs, "thumbs"), (Cache::PlayerArt, "scaled_player_art"),
    (Cache::LastFrames, "last_frames"), (Cache::SongOrder, "song_order"),
];

impl Cache {
    #[inline]
    pub(crate) fn lookup(self, hit: bool) {
        if let Some(r) = RECORDER.get() {
            if r.enabled.load(Ordering::Relaxed) {
                r.lookups[self as usize][hit as usize].fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Event {
    start: u64,
    elapsed: u64,
    phase: &'static str,
    name: &'static str,
    generation: u64,
    items: usize,
    bytes: usize,
    ok: bool,
}

struct Recorder {
    clock: fn() -> u64,
    origin: u64,
    events: Box<[OnceLock<Event>]>,
    claimed: AtomicUsize,
    enabled: AtomicBool,
    dropped: AtomicUsize,
    cache_only: bool,
    lookups: [[AtomicUsize; 2]; CACHES.len()],
}

impl Recorder {
    fn new(clock: fn() -> u64, cache_only: bool) -> Self {
        let events = (0..CAPACITY).map(|_| OnceLock::new()).collect();
        Self { clock, origin: clock(), events, claimed: AtomicUsize::new(0), cache_only,
               lookups: Default::default(), enabled: AtomicBool::new(true),
               dropped: AtomicUsize::new(0) }
    }

    fn push(&self, event: Event) {
        // Reserve a unique cell. A preempted worker cannot prevent the UI
        // from recording a different event or make it wait for the worker.
        let index = self.claimed.fetch_update(Ordering::Relaxed, Ordering::Relaxed,
            |n| (n < CAPACITY).then_some(n + 1));
        match index {
            Ok(i) => { let _ = self.events[i].set(event); }
            Err(SEALED) => {}
            Err(_) => { self.dropped.fetch_add(1, Ordering::Relaxed); }
        }
    }

    fn export(&self, mut out: impl Write) -> io::Result<(usize,usize)> {
        self.enabled.store(false, Ordering::Relaxed);
        let now = (self.clock)();
        let end = self.claimed.swap(SEALED, Ordering::AcqRel);
        if end == SEALED { return Err(io::Error::other("task log already exported")); }
        writeln!(out, "now_ms,phase,name,start_us,duration_us,result,generation,items,bytes")?;
        let mut lines = 0;
        for cell in &self.events[..end] {
            // An event reserved but not written at the cutoff is incomplete.
            // Never block export waiting for it or claim complete delivery.
            let Some(e) = cell.get() else {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            writeln!(out, "{},{},{},{},{},{},{},{},{}", e.start.saturating_sub(self.origin)/1000,
                     e.phase, e.name, e.start, e.elapsed, u8::from(e.ok), e.generation, e.items, e.bytes)?;
            lines += 1;
        }
        for &(cache, name) in CACHES {
            for (counter, phase) in self.lookups[cache as usize].iter().zip(["miss","hit"]) {
                let count = counter.load(Ordering::Relaxed);
                if count == 0 { continue; }
                writeln!(out, "{},{},{},{},0,1,0,{},0", now.saturating_sub(self.origin)/1000,
                         phase, name, now, count)?;
                lines += 1;
            }
        }
        out.flush()?;
        Ok((lines,self.dropped.load(Ordering::Relaxed)))
    }
}

pub(crate) fn enable(clock: fn() -> u64, cache_only: bool) {
    RECORDER.get_or_init(|| Recorder::new(clock, cache_only));
}

pub(crate) fn export(path: &str) -> io::Result<(usize,usize)> {
    let recorder = RECORDER.get().ok_or_else(|| io::Error::other("diagnostics disabled"))?;
    let f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    recorder.export(io::BufWriter::new(f))
}

#[inline]
pub(crate) fn start() -> u64 {
    match RECORDER.get() {
        Some(r) if !r.cache_only && r.enabled.load(Ordering::Relaxed) => (r.clock)(),
        _ => 0,
    }
}

#[inline]
pub(crate) fn finish(start: u64, phase: &'static str, name: &'static str, generation: u64,
                     items: usize, bytes: usize, ok: bool) {
    if start == 0 { return; }
    let Some(r) = RECORDER.get() else { return; };
    let elapsed = (r.clock)().saturating_sub(start);
    r.push(Event { start, elapsed, phase, name, generation, items, bytes, ok });
}

#[inline]
pub(crate) fn count(phase: &'static str, name: &'static str, generation: u64, items: usize, bytes: usize) {
    if let Some(r) = RECORDER.get() {
        if !r.enabled.load(Ordering::Relaxed) { return; }
        let start = (r.clock)();
        r.push(Event { start, elapsed: 0, phase, name, generation, items, bytes, ok:true });
    }
}

#[cfg(test)]
#[test]
fn recorder_has_a_hard_limit_and_never_waits_for_a_contention_event() {
    let r = Recorder::new(|| 100, false);
    let event = || Event { start: 1200, elapsed: 120, phase:"worker", name:"test",
                           generation:7,items:1,bytes:32,ok:true };
    // Slot zero models a writer preempted between reservation and publication.
    r.claimed.store(1, Ordering::Relaxed);
    for _ in 0..=CAPACITY { r.push(event()); }
    let mut csv = Vec::new();
    assert_eq!(r.export(&mut csv).unwrap(), (CAPACITY - 1,3));
    assert!(csv.starts_with(b"now_ms,phase,"));
    assert!(csv.ends_with(b"1,worker,test,1200,120,1,7,1,32\n"));
    r.push(event());
    assert_eq!(r.claimed.load(Ordering::Relaxed), SEALED);
    assert!(r.export(io::sink()).is_err());
}

#[test]
fn concurrent_tasks_publish_each_event_exactly_once() {
    let r = Recorder::new(|| 100, false);
    std::thread::scope(|s| {
        for id in 0..4 {
            let recorder = &r;
            s.spawn(move || {
                for i in 0..256 {
                    recorder.push(Event { start: 1000, elapsed: 1, phase: "test", name: "multi",
                        generation: 256*id+i, items: 1, bytes: 0, ok: true });
                }
            });
        }
    });
    let mut ids: Vec<_> = r.events.iter().filter_map(|s| s.get().map(|e| e.generation)).collect();
    ids.sort_unstable();
    assert!(ids.into_iter().eq(0..1024));
    assert_eq!(r.export(io::sink()).unwrap(), (1024, 0));
}

#[test]
fn stress_lookups_use_constant_space_and_leave_the_event_budget_free() {
    let r = Recorder::new(|| 200, true);
    for &(cache, _) in CACHES {
        r.lookups[cache as usize][1].store(150_000, Ordering::Relaxed);
    }
    r.lookups[Cache::Glyphs as usize][0].store(20, Ordering::Relaxed);
    let mut csv = Vec::new();
    assert_eq!(r.export(&mut csv).unwrap(), (CACHES.len()+1,0));
    assert!(r.events.iter().all(|s| s.get().is_none()));
    let s = std::str::from_utf8(&csv).unwrap();
    assert!(s.contains(",hit,glyphs,200,0,1,0,150000,0"));
    assert!(s.contains(",miss,glyphs,200,0,1,0,20,0"));
}
