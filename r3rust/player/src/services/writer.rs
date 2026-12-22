//! One writer per destination. Only the latest complete pending snapshot matters.
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

#[derive(Default)]
struct Slot<T> {
    pending: Option<T>,
    closing: bool,
}

pub(crate) struct LatestWriter<T> {
    shared: Arc<(Mutex<Slot<T>>, Condvar)>,
    thread: Option<JoinHandle<()>>,
    pending_kind: &'static str,
}

impl<T: Send + 'static> LatestWriter<T> {
    pub fn new(name: &str, write: impl FnMut(T) + Send + 'static) -> std::io::Result<Self> {
        Self::with_kind(name, "pending_write", write)
    }

    pub fn with_kind(
        name: &str,
        pending_kind: &'static str,
        mut write: impl FnMut(T) + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new((
            Mutex::new(Slot {
                pending: None,
                closing: false,
            }),
            Condvar::new(),
        ));
        let worker = shared.clone();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            unsafe {
                libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            }
            let (lock, wake) = &*worker;
            loop {
                let job = {
                    let slot = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let mut slot = wake
                        .wait_while(slot, |s| !s.closing && s.pending.is_none())
                        .unwrap_or_else(|e| e.into_inner());
                    slot.pending.take()
                };
                let Some(job) = job else { return };
                write(job);
            }
        })?;
        Ok(Self {
            shared,
            thread: Some(thread),
            pending_kind,
        })
    }

    pub fn submit(&self, job: T) {
        let (lock, wake) = &*self.shared;
        let old = lock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .replace(job);
        wake.notify_one();
        if old.is_some() {
            super::telemetry::count("discard", self.pending_kind, 0, 1, 0);
        }
        drop(old);
    }

    pub fn pending(&self) -> bool {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .is_some()
    }
}

impl<T> LatestWriter<T> {
    /// Only for disposable reads. An in-flight job owns its reply channel
    /// and exits the worker on return, even if the UI has already reopened.
    pub(crate) fn cancel_reads(mut self) {
        self.close_slot(true);
        drop(self.thread.take());
    }

    fn close_slot(&self, discard_pending: bool) {
        let (lock, wake) = &*self.shared;
        let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
        slot.closing = true;
        let discarded = if discard_pending { slot.pending.take() } else { None };
        drop(slot);
        wake.notify_one();
        drop(discarded);
    }
}

impl<T> Drop for LatestWriter<T> {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.close_slot(false);
        if thread.join().is_err() {
            eprintln!("snapshot writer exited abnormally");
        }
    }
}

pub(crate) fn replace(path: &str, text: &str) -> std::io::Result<()> {
    if super::storage::protected(path) {
        return super::storage::save(path, text);
    }
    let tmp = format!("{path}.tmp");
    let kind = if path.ends_with("library.txt") {
        "library"
    } else {
        "state"
    };
    let t = super::telemetry::start();
    let result = std::fs::write(&tmp, text);
    super::telemetry::finish(t, kind, "tmp_write", 0, 1, text.len(), result.is_ok());
    result?;
    let t = super::telemetry::start();
    let result = std::fs::rename(tmp, path);
    super::telemetry::finish(t, kind, "rename", 0, 1, text.len(), result.is_ok());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn slow_write_never_holds_slot_and_shutdown_drains_latest() {
        let (entered, jobs) = channel();
        let (release, blocked) = channel();
        let writer = LatestWriter::new("test", move |n| {
            entered.send(n).unwrap();
            if n == 0 {
                blocked
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap();
            }
        })
        .unwrap();
        writer.submit(0);
        assert_eq!(jobs.recv().unwrap(), 0);
        for n in 1..=100 {
            writer.submit(n);
        }
        release.send(()).unwrap();
        drop(writer);
        assert_eq!(jobs.try_iter().collect::<Vec<_>>(), [100]);
    }
}

// One coalescing slot per preference file. The worker never holds the lock over I/O.
pub(crate) struct SettingsWriter {
    pending: Arc<Mutex<std::collections::BTreeMap<&'static str, String>>>,
    worker: LatestWriter<()>,
}
impl SettingsWriter {
    pub fn new() -> std::io::Result<Self> {
        let pending = Arc::new(Mutex::new(
            std::collections::BTreeMap::<&'static str, String>::new(),
        ));
        let queue = pending.clone();
        let worker = LatestWriter::new("settings", move |()| {
            let files = std::mem::take(&mut *queue.lock().unwrap_or_else(|e| e.into_inner()));
            for (path, text) in files {
                if let Err(e) = replace(path, &text) {
                    eprintln!("save {path}: {e}");
                }
            }
        })?;
        Ok(Self { pending, worker })
    }
    pub fn save(&self, path: &'static str, text: String) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, text);
        self.worker.submit(());
    }
}

#[test]
fn preference_shutdown_drains_latest_value_per_path() {
    let root = std::env::temp_dir().join(format!("r3-preferences-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = |file: &str| -> &'static str {
        Box::leak(
            root.join(file)
                .to_str()
                .unwrap()
                .to_owned()
                .into_boxed_str(),
        )
    };
    let a = path("layout");
    let b = path("favorites");
    let writer = SettingsWriter::new().unwrap();
    for i in 0..30 {
        writer.save(a, i.to_string());
        writer.save(b, (2 * i).to_string());
    }
    drop(writer);
    assert_eq!(std::fs::read_to_string(a).unwrap(), "29");
    assert_eq!(std::fs::read_to_string(b).unwrap(), "58");
    std::fs::remove_dir_all(root).unwrap();
}
