//! 排查内存用的全局分配器：未启用时直接转发 System，不做计数；设了
//! `R3_ALLOC_LOG` 时把每次 ≥256KB 的分配/释放连同存活字节和线程 id 写进 stderr。
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
const MIN: usize = 256 * 1024;
const MAX_LINES: usize = 800;

pub struct LogAlloc;

unsafe impl GlobalAlloc for LogAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !ON.load(Relaxed) {
            return System.alloc(l);
        }
        let p = System.alloc(l);
        if !p.is_null() {
            let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
            if l.size() >= MIN {
                log('+', l.size(), live);
            }
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !ON.load(Relaxed) {
            return System.dealloc(p, l);
        }
        System.dealloc(p, l);
        let live = live_sub(l.size());
        if l.size() >= MIN {
            log('-', l.size(), live);
        }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if !ON.load(Relaxed) {
            return System.realloc(p, l, n);
        }
        let q = System.realloc(p, l, n);
        if !q.is_null() {
            let live = if n >= l.size() {
                LIVE.fetch_add(n - l.size(), Relaxed) + (n - l.size())
            } else {
                live_sub(l.size() - n)
            };
            if l.size() >= MIN || n >= MIN {
                log(if n >= l.size() { '+' } else { '~' }, n.max(l.size()), live);
            }
        }
        q
    }
}

/// 统计开启前分配的内存可能在开启后释放；饱和到 0，避免日志出现
/// usize 回绕。只影响 R3_ALLOC_LOG 诊断，不参与实际分配决策。
fn live_sub(n: usize) -> usize {
    let mut cur = LIVE.load(Relaxed);
    loop {
        let next = cur.saturating_sub(n);
        match LIVE.compare_exchange_weak(cur, next, Relaxed, Relaxed) {
            Ok(_) => return next,
            Err(seen) => cur = seen,
        }
    }
}

fn log(kind: char, size: usize, live: usize) {
    if !ON.load(Relaxed) || COUNT.fetch_add(1, Relaxed) >= MAX_LINES {
        return;
    }
    let t0 = T0.get_or_init(Instant::now);
    eprintln!(
        "alloc {kind} {size} live={live} thread={:?} t={}ms",
        std::thread::current().id(),
        t0.elapsed().as_millis()
    );
}

pub fn init() {
    ON.store(std::env::var_os("R3_ALLOC_LOG").is_some(), Relaxed);
}

#[global_allocator]
static ALLOC: LogAlloc = LogAlloc;
