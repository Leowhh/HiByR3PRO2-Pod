//! Panel geometry, backlight, double buffering and synchronized page flips.

use crate::graphics::canvas;
use crate::platform::panel_power;
use crate::runtime::display_policy;
use crate::canvas::Pixel;
use crate::shell::{H, Shell, W};
use std::ffi::CString;
use std::fs::write as fs_write;
use std::os::raw::c_int;
use std::ptr;
use crate::platform::io::read_i64;
use crate::runtime::diagnostics::ui_diag;

// ioctl 请求码在 libc 里的形参类型随目标变化：mipsel 上是 i32，x86_64 宿主
// 测试上是 c_ulong。这里统一保持 i32，调用处用 `as _` 让目标决定宽度。
const FBIOGET_VSCREENINFO: c_int = 0x4600;
const FBIOGET_FSCREENINFO: c_int = 0x4602;
const FBIOPAN_DISPLAY: c_int = 0x4606;
pub(crate) const FBIOBLANK: c_int = 0x4611;
pub(crate) const FB_BLANK_UNBLANK: c_int = 0;

pub(crate) const BL_PATH: &str = "/sys/class/backlight/backlight_pwm0/brightness";
const BL_MAX: &str = "/sys/class/backlight/backlight_pwm0/max_brightness";

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FbVarScreeninfo {
    pub(crate) xres: u32,
    pub(crate) yres: u32,
    pub(crate) xres_virtual: u32,
    pub(crate) yres_virtual: u32,
    xoffset: u32,
    pub(crate) yoffset: u32,
    pub(crate) bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pub(crate) pixclock: u32,
    pub(crate) left_margin: u32,
    pub(crate) right_margin: u32,
    pub(crate) upper_margin: u32,
    pub(crate) lower_margin: u32,
    pub(crate) hsync_len: u32,
    pub(crate) vsync_len: u32,
    pub(crate) sync: u32,
    pub(crate) vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

impl Default for FbVarScreeninfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: u32,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    pub(crate) line_length: u32,
    mmio_start: u32,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

impl Default for FbFixScreeninfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

pub(crate) struct Fb {
    pub(crate) panel: panel_power::Panel,
    pub(crate) fd: c_int,
    pub(crate) var: FbVarScreeninfo,
    pub(crate) fix: FbFixScreeninfo,
    map: *mut u8,
    pub(crate) front: usize,
}

// The RGB666 panel is fed by a 32-bit XRGB8888 framebuffer.
fn front_page(v:&FbVarScreeninfo, f:&FbFixScreeninfo)->Option<usize> {
    let bytes = canvas::PIXEL_BYTES as u32;
    if (v.xres,v.yres)!=(W as u32,H as u32) || v.xres_virtual!=v.xres ||
        v.yres_virtual!=2*v.yres || v.xoffset!=0 || ![0,v.yres].contains(&v.yoffset) ||
        v.bits_per_pixel!=32 || (v.red.offset,v.green.offset,v.blue.offset)!=(16,8,0) ||
        (v.red.length,v.green.length,v.blue.length)!=(8,8,8) ||
        (v.red.msb_right | v.green.msb_right | v.blue.msb_right) != 0 || v.transp.length != 0 ||
        f.line_length!=bytes*v.xres ||
        f.line_length.checked_mul(2*v.yres)?>f.smem_len { return None; }
    Some((v.yoffset/v.yres) as usize)
}

#[test]
fn real_front_and_invalid_geometry(){
    let mut v=FbVarScreeninfo::default();
    let mut f=FbFixScreeninfo::default();
    v.xres=480;v.yres=720;v.xres_virtual=480;v.yres_virtual=1440;
    v.bits_per_pixel=32;v.red.offset=16;v.green.offset=8;
    v.red.length=8;v.green.length=8;v.blue.length=8;
    f.line_length=1920;f.smem_len=f.line_length*1440;
    let mut wrong=v;
    wrong.bits_per_pixel=16;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.xres_virtual+=1;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.yres_virtual+=1;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.green.length=7;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.transp.length=8;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;
    std::mem::swap(&mut wrong.red,&mut wrong.blue);
    assert_eq!(front_page(&wrong,&f),None);
    let mut bad=f;
    bad.line_length+=4;bad.smem_len=bad.line_length*1440;
    assert_eq!(front_page(&v,&bad),None);
    assert_eq!(front_page(&v,&f),Some(0));
    v.yoffset=720;assert_eq!(front_page(&v,&f),Some(1));
    v.yoffset=719;assert_eq!(front_page(&v,&f),None);
    v.yoffset=0;f.smem_len-=1;assert_eq!(front_page(&v,&f),None);
    f.line_length=u32::MAX-3;assert_eq!(front_page(&v,&f),None);
}

impl Fb {
    pub(crate) fn open() -> Option<Fb> {
        let path = CString::new("/dev/fb0").ok()?;
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR) };
        if fd < 0 {
            return None;
        }
        let mut var = FbVarScreeninfo::default();
        let mut fix = FbFixScreeninfo::default();
        unsafe {
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut var) < 0
                || libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix) < 0
            {
                libc::close(fd);
                return None;
            }
            let Some(front)=front_page(&var,&fix) else {libc::close(fd);return None;};
            let map = libc::mmap(
                ptr::null_mut(),
                fix.smem_len as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            );
            if map == libc::MAP_FAILED {
                libc::close(fd);
                return None;
            }
            libc::ioctl(fd, FBIOBLANK as _, FB_BLANK_UNBLANK);
            Some(Fb {
                panel: panel_power::Panel::default(),
                fd,
                var,
                fix,
                map: map as *mut u8,
                front,
            })
        }
    }

    pub(crate) fn wake_display(&mut self, display: &mut display_policy::Display, brightness: i32) {
        let ok = self.panel.resume(self.fd);
        if ok {
            self.sync_front();
            display.wake();
            set_backlight_percent(brightness);
        }
        ui_diag(&format!(
            "wake ok={ok} lit={} panel={}",
            display.lit,
            self.panel.mode_name()
        ));
    }

    pub(crate) fn frame(&self, buf: usize) -> *mut Pixel {
        unsafe {
            self.map
                .add(buf * self.fix.line_length as usize * self.var.yres as usize)
                as *mut Pixel
        }
    }

    pub(crate) fn flip(&mut self, buf: usize) -> bool {
        let mut request=self.var;
        request.yoffset = buf as u32 * request.yres;
        let ok = unsafe { libc::ioctl(self.fd, FBIOPAN_DISPLAY as _, &mut request) >= 0 };
        if ok {
            self.front = buf;
            self.var.yoffset = buf as u32 * self.var.yres;
        } else {
            self.sync_front();
        }
        ok
    }

    pub(crate) fn sync_front(&mut self) {
        let mut current=self.var;
        if unsafe{libc::ioctl(self.fd,FBIOGET_VSCREENINFO as _,&mut current)}>=0 {
            if let Some(front)=front_page(&current,&self.fix){
                self.var=current;
                self.front=front;
            }
        }
    }

    pub(crate) fn stride(&self) -> usize {
        self.fix.line_length as usize / canvas::PIXEL_BYTES
    }

    // 双缓冲由 `front` 索引保证同一时刻只有 UI 线程写 back 缓冲；fb0 的
    // mmap 生命周期覆盖整个 Fb，调用方不会跨 flip 持有这个切片。
    #[allow(clippy::mut_from_ref)]
    pub(crate) fn buf_mut(&self, buf: usize) -> &mut [Pixel] {
        let n = self.stride() * H as usize;
        unsafe { std::slice::from_raw_parts_mut(self.frame(buf), n) }
    }
}

pub(crate) fn dump_frame(fb: &Fb, buf: usize) {
    if std::env::var_os("R3_DUMP").is_none() {
        return;
    }
    let p = fb.frame(buf) as *const u8;
    let n = fb.fix.line_length as usize * fb.var.yres as usize;
    let data = unsafe { std::slice::from_raw_parts(p, n) };
    match std::fs::write("/usr/data/r3dev/frame.raw", data) {
        Ok(()) => eprintln!("dumped frame.raw {} bytes", n),
        Err(e) => eprintln!("dump failed: {}", e),
    }
}

pub(crate) fn bl_max() -> i32 {
    static MAX: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| read_i64(BL_MAX).unwrap_or(101).clamp(2, 255) as i32)
}

pub(crate) fn boot_brightness(saved:Option<i32>,raw:Option<i64>,max:i32)->i32 {
    saved.filter(|v|(5..=100).contains(v)).or_else(||raw.filter(|v|*v>0)
        .map(|v|(v.min(max as i64)*100/(max-1).max(1) as i64).clamp(5,100) as i32)).unwrap_or(60)
}

pub(crate) fn set_backlight_percent(v: i32) {
    let max = bl_max();
    // 这块屏在占空比写满（max_brightness=101）时背光会直接熄灭，所以
    // 永远留一级：100% 对应 raw 100，而不是 101。
    let raw = (v.clamp(5, 100) * (max - 1) / 100).clamp(1, max - 1);
    let _ = fs_write(BL_PATH, format!("{}\n", raw));
}

fn backlight_off() {
    let _ = fs_write(BL_PATH, "0\n");
}

// One transition for the power key, screen timeout and sleep timer. A
// finger already on the display must not finish its action on the next wake.
pub(crate) fn blank_display(display: &mut display_policy::Display, shell: &mut Shell, now: u64) {
    shell.saver_since = None;
    if display.lit {
        backlight_off();
        if display.asleep() { shell.cancel_touch(); }
    }
    if shell.prefs.get("lock") == 1 { shell.lock_now(now); }
}
