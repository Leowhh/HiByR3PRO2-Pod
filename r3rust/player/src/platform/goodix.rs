//! Goodix health monitoring and requests for touch device recovery.

use std::ffi::CString;
use std::os::raw::c_int;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// 读 Goodix 触摸中断计数，只在长帧/卡顿诊断时调用，用于区分“界面画得慢”
/// 与“触摸中断根本没进来”。
pub(crate) fn goodix_irqs() -> u32 {
    std::fs::read_to_string("/proc/interrupts")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.contains("Goodix"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

pub(crate) const GOODIX_DRV: &str = "/sys/bus/i2c/drivers/Goodix-TS";
pub(crate) const GOODIX_DEV: &str = "1-0014";
const TOUCH_LOW_CONFIRM: Duration = Duration::from_millis(350);
const TOUCH_PROBE_PERIOD: Duration = Duration::from_secs(15);

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrIoctlData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

/// 只读 Goodix 产品 ID (0x8140..0x8143)；实测返回 ASCII "967\0"。
/// 仅当亮屏空闲且无触摸中断一段时间后调用，不参与热路径。
fn goodix_product_id() -> Option<[u8; 4]> {
    const I2C_RDWR: libc::c_ulong = 0x0707;
    let fd = unsafe { libc::open(b"/dev/i2c-1\0".as_ptr() as _, libc::O_RDWR) };
    if fd < 0 {
        return None;
    }
    let mut addr = [0x81u8, 0x40];
    let mut out = [0u8; 4];
    let mut msgs = [
        I2cMsg {
            addr: 0x14,
            flags: 0,
            len: 2,
            buf: addr.as_mut_ptr(),
        },
        I2cMsg {
            addr: 0x14,
            flags: 1,
            len: 4,
            buf: out.as_mut_ptr(),
        },
    ];
    let mut data = I2cRdwrIoctlData {
        msgs: msgs.as_mut_ptr(),
        nmsgs: 2,
    };
    let r = unsafe { libc::ioctl(fd, I2C_RDWR as _, &mut data) };
    unsafe {
        libc::close(fd);
    }
    if r < 0 {
        return None;
    }
    Some(out)
}

/// Goodix TS 挂在 i2c-1，驱动把中断脚 PA16 配成 IRQ。驱动异常时会把中断
/// 屏蔽但保留 INT 低电平，仅靠 /proc/interrupts 只能看到“计数不动”。
pub(crate) fn ensure_gpio_debugfs() -> bool {
    let gpio = "/sys/kernel/debug/gpio";
    if Path::new(gpio).exists() {
        return true;
    }
    let _ = std::fs::create_dir_all("/sys/kernel/debug");
    unsafe {
        libc::mount(
            b"none\0".as_ptr() as _,
            b"/sys/kernel/debug\0".as_ptr() as _,
            b"debugfs\0".as_ptr() as _,
            0,
            ptr::null(),
        );
    }
    Path::new(gpio).exists()
}

/// Some(true)=INT 持续拉低未被驱动取走；Some(false)=空闲高电平；None=不可读。
pub(crate) fn goodix_int_low() -> Option<bool> {
    let s = std::fs::read_to_string("/sys/kernel/debug/gpio").ok()?;
    let l = s.lines().find(|l| l.contains("GTP INT"))?;
    let mut it = l.split_whitespace();
    while let Some(w) = it.next() {
        if w == "in" {
            return Some(it.next() == Some("lo"));
        }
    }
    None
}

pub(crate) fn open_input_path(name: &str) -> c_int {
    match CString::new(name) {
        Ok(c) => unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) },
        Err(_) => -1,
    }
}

pub(crate) struct TouchReset {
    pub(crate) step: u8,
    pub(crate) at: Instant,
    pub(crate) retries: u32,
}

pub(crate) const TOUCH_REQ_NONE: u8 = 0;
pub(crate) const TOUCH_REQ_LOW: u8 = 1;
pub(crate) const TOUCH_REQ_DEAD: u8 = 2;
pub(crate) static TOUCH_MON_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(crate) static TOUCH_REQ: AtomicU8 = AtomicU8::new(TOUCH_REQ_NONE);

/// 在后台低优先级线程读 /proc/interrupts、debugfs GPIO 与 I2C 产品 ID，
/// 避免界面热路径反复分配和做系统调用。只在亮屏、面板运行且触摸节点有效时
/// 工作；发现 INT 低电平卡住或控制器不应答就通知界面线程复位。
pub(crate) fn spawn_touch_monitor(gpio_debug: bool) {
    let _ = std::thread::Builder::new()
        .name("touch-mon".into())
        .spawn(move || {
            unsafe {
                libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            }
            let mut baseline = true;
            let mut last_count = 0u32;
            let mut last_irq = Instant::now();
            let mut alive_next = Instant::now();
            loop {
                if !TOUCH_MON_ACTIVE.load(Ordering::Relaxed) {
                    baseline = true;
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                if baseline {
                    last_count = goodix_irqs();
                    last_irq = Instant::now();
                    alive_next = last_irq + TOUCH_PROBE_PERIOD;
                    baseline = false;
                }
                std::thread::sleep(Duration::from_millis(250));
                if !TOUCH_MON_ACTIVE.load(Ordering::Relaxed) {
                    baseline = true;
                    continue;
                }
                let count = goodix_irqs();
                if count != last_count {
                    last_count = count;
                    last_irq = Instant::now();
                    alive_next = last_irq + TOUCH_PROBE_PERIOD;
                    continue;
                }
                let idle = last_irq.elapsed();
                if gpio_debug && idle >= TOUCH_LOW_CONFIRM && goodix_int_low() == Some(true) {
                    TOUCH_REQ.store(TOUCH_REQ_LOW, Ordering::Relaxed);
                    baseline = true;
                    continue;
                }
                if idle >= TOUCH_PROBE_PERIOD && Instant::now() >= alive_next {
                    alive_next = Instant::now() + TOUCH_PROBE_PERIOD;
                    let alive =
                        goodix_product_id().is_some_and(|id| id != [0; 4] && id != [0xff; 4]);
                    if !alive {
                        TOUCH_REQ.store(TOUCH_REQ_DEAD, Ordering::Relaxed);
                        baseline = true;
                    }
                }
            }
        });
}
