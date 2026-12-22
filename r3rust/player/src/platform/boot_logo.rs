//! The R3 Pro II S11jpeg_display_shell runs before userdata mounts.
//! Only the *second* eraseblock of "ota" is the OEM theme slot.
//! Never use a NAND writer that can skip a bad block into a different slot.
use crate::services::writer::LatestWriter;
use std::io;

const BLOCK: usize = 0x20000;
const PAGE: usize = 2048;
const LIGHT: &[u8; 7] = b"theme:1";
const DARK: &[u8; 7] = b"theme:2";

fn check(ok: bool, why: &'static str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, why))
    }
}

fn decode(data: &[u8]) -> io::Result<bool> {
    check(
        data.len() == BLOCK && data[7..].iter().all(|&b| b == 0xff),
        "unexpected theme block layout",
    )?;
    check(
        &data[..7] == DARK || &data[..7] == LIGHT,
        "unknown theme marker",
    )?;
    Ok(&data[..7] == DARK)
}

trait Slot {
    fn read_block(&mut self, buf: &mut [u8]) -> io::Result<()>;
    fn replace(&mut self, page: &[u8; PAGE]) -> io::Result<()>;
}

fn sync(slot: &mut impl Slot, target: Option<bool>) -> io::Result<bool> {
    let mut buf = vec![0; BLOCK];
    slot.read_block(&mut buf)?;
    let old = decode(&buf)?;
    if let Some(dark) = target.filter(|&v| v != old) {
        let mut page = [0xff; PAGE];
        page[..7].copy_from_slice(if dark { DARK } else { LIGHT });
        slot.replace(&page)?;
        slot.read_block(&mut buf)?;
        check(decode(&buf)? == dark, "theme readback failed")?;
        return Ok(dark);
    }
    Ok(old)
}

#[cfg(all(target_os = "linux", target_arch = "mips", not(test)))]
mod nand {
    use super::*;
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::unix::{
        fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    };

    // Linux MIPS o32 mtd-abi.h. _IOC_WRITE = 4, _IOC_READ = 2, 13 size bits.
    const MEMGETINFO: u32 = 0x40204d01;
    const MEMGETBADBLOCK: u32 = 0x80084d0b;
    const MEMERASE: u32 = 0x80084d02;
    const OFFSET: u64 = BLOCK as u64;

    pub fn run(target: Option<bool>) -> io::Result<bool> {
        let script = fs::read_to_string("/etc/init.d/S11jpeg_display_shell")?;
        check(
            script.contains("nanddump -q -s 0x20000 -l 7 /dev/mtd5 -a")
                && script.contains("/etc/logo1.jpeg")
                && script.contains("/etc/logo2.jpeg"),
            "unknown boot logo selector",
        )?;
        for (key, expected) in [
            ("name", "ota"),
            ("type", "nand"),
            ("dev", "90:10"),
            ("size", "524288"),
            ("erasesize", "131072"),
            ("writesize", "2048"),
        ] {
            check(
                fs::read_to_string(format!("/sys/class/mtd/mtd5/{key}"))?.trim() == expected,
                "unexpected MTD layout",
            )?;
        }
        let f = OpenOptions::new()
            .read(true)
            .write(target.is_some())
            .custom_flags(libc::O_NOFOLLOW)
            .open("/dev/mtd5")?;
        let st = f.metadata()?;
        check(
            st.file_type().is_char_device() && st.rdev() == 0x5a0a,
            "wrong MTD node",
        )?;
        let fd = f.as_raw_fd();
        let mut info = [0u32; 8];
        let offset = OFFSET as i64;
        // SAFETY: mtd_info_user is 32 bytes, the bad-block offset is loff_t.
        check(
            unsafe { libc::ioctl(fd, MEMGETINFO as _, info.as_mut_ptr()) } == 0
                && info[0] & 255 == 4
                && info[2..5] == [524288, BLOCK as u32, PAGE as u32],
            "unsupported NAND geometry",
        )?;
        check(
            unsafe { libc::ioctl(fd, MEMGETBADBLOCK as _, &offset) } == 0,
            "theme block bad or unreadable",
        )?;
        sync(&mut ThemeSlot(f), target)
    }

    struct ThemeSlot(File);

    impl Slot for ThemeSlot {
        fn read_block(&mut self, buf: &mut [u8]) -> io::Result<()> {
            check(
                self.0.seek(SeekFrom::Start(OFFSET))? == OFFSET,
                "theme seek failed",
            )?;
            self.0.read_exact(buf)
        }
        fn replace(&mut self, page: &[u8; PAGE]) -> io::Result<()> {
            let fd = self.0.as_raw_fd();
            check(
                self.0.seek(SeekFrom::Start(OFFSET))? == OFFSET,
                "theme seek failed",
            )?;
            let erase = [OFFSET as u32, BLOCK as u32];
            // SAFETY: erase_info_user = two u32 values, both fixed at 128 KiB.
            if unsafe { libc::ioctl(fd, MEMERASE as _, erase.as_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            check(
                self.0.seek(SeekFrom::Start(OFFSET))? == OFFSET,
                "write seek failed",
            )?;
            check(self.0.write(page)? == PAGE, "short NAND write")
        }
    }
}

#[derive(Default)]
struct Changes {
    dark: bool,
    deadline: Option<u64>,
}
impl Changes {
    fn observe(&mut self, dark: bool, now: u64) -> Option<bool> {
        if self.dark != dark {
            self.dark = dark;
            self.deadline = Some(now + 3000);
        }
        if self.deadline.is_some_and(|t| now >= t) {
            self.deadline = None;
            return Some(dark);
        }
        None
    }
}

pub struct Monitor {
    changes: Changes,
    writer: LatestWriter<Option<bool>>,
}
impl Monitor {
    pub fn new(dark: bool, enabled: bool) -> Option<Self> {
        if !enabled {
            return None;
        }
        #[cfg(all(target_os = "linux", target_arch = "mips", not(test)))]
        {
            let writer = LatestWriter::new("boot-logo", |target| match nand::run(target) {
                Ok(dark) => eprintln!("boot-logo verified dark={dark} requested={target:?}"),
                Err(e) => eprintln!("boot-logo sync skipped or failed: {e}"),
            })
            .map_err(|e| eprintln!("boot-logo worker: {e}"))
            .ok()?;
            writer.submit(None); // Read-only boot check. Never erase during startup.
            Some(Self {
                changes: Changes {
                    dark,
                    deadline: None,
                },
                writer,
            })
        }
        #[cfg(not(all(target_os = "linux", target_arch = "mips", not(test))))]
        {
            let _ = dark;
            None
        }
    }

    pub fn tick(&mut self, dark: bool, now: u64) {
        if let Some(value) = self.changes.observe(dark, now) {
            self.writer.submit(Some(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mock(Vec<u8>, usize, bool);
    impl Slot for Mock {
        fn read_block(&mut self, buf: &mut [u8]) -> io::Result<()> {
            buf.copy_from_slice(&self.0);
            Ok(())
        }
        fn replace(&mut self, page: &[u8; PAGE]) -> io::Result<()> {
            self.1 += 1;
            if !self.2 {
                self.0[..PAGE].copy_from_slice(page);
            }
            Ok(())
        }
    }

    #[test]
    fn only_known_theme_block_can_change_and_readback_is_required() {
        let mut slot = Mock(vec![255; BLOCK], 0, false);
        assert!(sync(&mut slot, Some(true)).is_err());
        slot.0[..7].copy_from_slice(DARK);
        slot.0[BLOCK - 1] = 0;
        assert!(sync(&mut slot, Some(false)).is_err());
        slot.0[BLOCK - 1] = 255;
        assert!(sync(&mut slot, None).unwrap());
        assert!(sync(&mut slot, Some(true)).unwrap());
        assert_eq!(slot.1, 0);
        assert!(!sync(&mut slot, Some(false)).unwrap());
        assert_eq!(&slot.0[..7], LIGHT);
        assert!(sync(&mut slot, Some(true)).unwrap());
        assert_eq!(slot.1, 2);
        slot.2 = true;
        assert!(sync(&mut slot, Some(false)).is_err());
        assert_eq!(slot.1, 3);
    }

    #[test]
    fn coalesce_theme_changes_without_startup_or_periodic_writes() {
        let mut changes = Changes::default();
        assert_eq!(changes.observe(false, 9999), None);
        assert_eq!(changes.observe(true, 10000), None);
        assert_eq!(changes.observe(false, 10500), None);
        assert_eq!(changes.observe(true, 11000), None);
        assert_eq!(changes.observe(true, 13999), None);
        assert_eq!(changes.observe(true, 14000), Some(true));
        assert_eq!(changes.observe(true, 99999), None);
        assert!(Monitor::new(false, true).is_none());
    }
}
