//! 界面线程与后台线程之间的非阻塞通道。
//!
//! 设备是单核，主线程 nice -12，后台线程 nice 5/15。std 的有界 mpsc 在
//! try_send/try_recv 碰到对端正在改写槽位时会用 `spin_heavy` + `sched_yield`
//! 忙等；高优先级的界面线程一旦撞上，会把低优先级的对端饿死几百毫秒。
//! 这里界面侧只用 `try_lock`，拿不到锁就当作本次空/满直接返回，绝不自旋或
//! 睡眠；后台侧才允许阻塞在条件变量上。

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, TryLockError};

struct Inner<T> {
    state: Mutex<State<T>>,
    cv: Condvar,
    cap: usize,
}

struct State<T> {
    items: VecDeque<T>,
    closed: bool,
}

pub struct UiSender<T> {
    inner: Arc<Inner<T>>,
}

pub struct UiReceiver<T> {
    inner: Arc<Inner<T>>,
}

pub enum TrySendError<T> {
    Full(T),
    Disconnected(T),
}

impl<T> fmt::Debug for TrySendError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrySendError::Full(_) => write!(f, "Full"),
            TrySendError::Disconnected(_) => write!(f, "Disconnected"),
        }
    }
}

pub struct SendError<T>(pub T);

impl<T> fmt::Debug for SendError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SendError")
    }
}

pub struct RecvError;

impl fmt::Debug for RecvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RecvError")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryRecvError {
    Empty,
    Disconnected,
}

pub fn channel<T>(cap: usize) -> (UiSender<T>, UiReceiver<T>) {
    let inner = Arc::new(Inner {
        state: Mutex::new(State { items: VecDeque::new(), closed: false }),
        cv: Condvar::new(),
        cap: cap.max(1),
    });
    (UiSender { inner: Arc::clone(&inner) }, UiReceiver { inner })
}

fn close_inner<T>(inner: &Arc<Inner<T>>) {
    let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
    st.closed = true;
    drop(st);
    inner.cv.notify_all();
}

impl<T> Drop for UiSender<T> {
    fn drop(&mut self) {
        close_inner(&self.inner);
    }
}

impl<T> Drop for UiReceiver<T> {
    fn drop(&mut self) {
        close_inner(&self.inner);
    }
}

impl<T> UiSender<T> {
    /// 界面线程调用：永不等待、永不自旋。锁被后台线程短暂占用时按“满”处理。
    pub fn try_send(&self, value: T) -> Result<(), TrySendError<T>> {
        let mut st = match self.inner.state.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Err(TrySendError::Full(value)),
            Err(TryLockError::Poisoned(g)) => g.into_inner(),
        };
        if st.closed {
            return Err(TrySendError::Disconnected(value));
        }
        if st.items.len() >= self.inner.cap {
            return Err(TrySendError::Full(value));
        }
        st.items.push_back(value);
        drop(st);
        self.inner.cv.notify_one();
        Ok(())
    }

    /// 后台线程调用：队列满时在条件变量上睡眠，不自旋。
    pub fn send(&self, value: T) -> Result<(), SendError<T>> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.closed {
                return Err(SendError(value));
            }
            if st.items.len() < self.inner.cap {
                st.items.push_back(value);
                drop(st);
                self.inner.cv.notify_one();
                return Ok(());
            }
            st = self.inner.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn is_closed(&self) -> bool {
        self.inner.state.try_lock().map_or(false, |st| st.closed)
    }
}

impl<T> UiReceiver<T> {
    /// 界面线程调用：永不等待、永不自旋。
    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        let mut st = match self.inner.state.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Err(TryRecvError::Empty),
            Err(TryLockError::Poisoned(g)) => g.into_inner(),
        };
        if let Some(v) = st.items.pop_front() {
            drop(st);
            // 唤醒因队列满而等待的后台生产者（如字形结果通道）。
            self.inner.cv.notify_one();
            return Ok(v);
        }
        if st.closed {
            Err(TryRecvError::Disconnected)
        } else {
            Err(TryRecvError::Empty)
        }
    }

    pub fn try_iter(&self) -> impl Iterator<Item = T> + '_ {
        std::iter::from_fn(|| self.try_recv().ok())
    }

    /// 后台线程调用：阻塞等待消息。
    pub fn recv(&self) -> Result<T, RecvError> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = st.items.pop_front() {
                drop(st);
                self.inner.cv.notify_one();
                return Ok(v);
            }
            if st.closed {
                return Err(RecvError);
            }
            st = self.inner.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// 最新值槽：后台线程覆盖写入，界面线程 try_take 永不等待。
pub struct UiSlot<T> {
    slot: Mutex<Option<T>>,
}

impl<T> UiSlot<T> {
    pub fn new() -> Self {
        Self { slot: Mutex::new(None) }
    }

    /// 后台线程写入；只覆盖，不排队。
    pub fn put(&self, value: T) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(value);
    }

    /// 界面线程取出最新值；锁被占用时本次跳过。
    pub fn try_take(&self) -> Option<T> {
        match self.slot.try_lock() {
            Ok(mut g) => g.take(),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(g)) => g.into_inner().take(),
        }
    }
}

impl<T> Default for UiSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}
