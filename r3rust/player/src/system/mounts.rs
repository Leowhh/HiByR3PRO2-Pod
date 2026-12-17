//! 挂载表：统一解析 `/proc/mounts`，替代散落在 shelf、peripherals 与 main
//! 里的 `sd_0` 硬编码与三份前缀列表。
//!
//! 只做文本处理，任何 I/O 失败由调用方降级为“未挂载”。角色判定同时校验
//! 块设备来源和真实挂载点：原厂 mdev 把 U 盘挂到 `/tmp/mass_storage/$MDEV`，
//! 但不能因此放宽到整个 `/tmp`。

/// TF 卡的两个历史挂载点。设备上实际使用的是前者。
pub const CARD_POINTS: [&str; 2] = ["/data/mnt/sd_0", "/usr/data/mnt/sd_0"];
/// U 盘可出现的挂载根。`/tmp/mass_storage/` 来自原厂 mass_storage_inserting.sh。
pub const USB_ROOTS: [&str; 6] = [
    "/tmp/mass_storage/",
    "/data/mnt/",
    "/usr/data/mnt/",
    "/mnt/",
    "/media/",
    "/run/media/",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Card,
    Usb,
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub dev: String,
    pub point: String,
    pub fstype: String,
    pub ro: bool,
    pub role: Role,
}

/// 只读原因。`Kernel` 是内核或文件系统给的，`Guarded` 是本机卡标识触发的
/// 主动保护；两者在 UI 上必须分开说，否则用户无法判断该不该重建曲库。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadOnly {
    Writable,
    Guarded,
    Kernel,
}

#[derive(Default, Debug)]
pub struct Table {
    pub entries: Vec<Entry>,
}

pub fn parse(text: &str) -> Table {
    let mut entries = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(dev), Some(point), Some(fstype)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let point = unescape(point);
        let ro = fields
            .next()
            .is_some_and(|opts| opts.split(',').any(|o| o == "ro"));
        let dev = unescape(dev);
        entries.push(Entry {
            role: role(&dev, &point),
            dev,
            point,
            fstype: fstype.to_string(),
            ro,
        });
    }
    Table { entries }
}

/// `/proc/mounts` 用八进制转义空格与制表符，路径里带空格时不还原会永远匹配不上。
/// 非转义部分按原始字节透传，中文目录名不能被拆成单字节字符。
fn unescape(s: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut it = s.as_bytes().iter().copied();
    while let Some(b) = it.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let digits: Vec<u8> = it.by_ref().take(3).collect();
        let decoded = (digits.len() == 3)
            .then(|| std::str::from_utf8(&digits).ok().and_then(|d| u8::from_str_radix(d, 8).ok()))
            .flatten();
        match decoded {
            Some(byte) => out.push(byte),
            None => {
                out.push(b'\\');
                out.extend_from_slice(&digits);
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mmc(src: &str) -> bool {
    src.starts_with("/dev/mmcblk") || src.starts_with("/dev/block/mmcblk")
}

fn scsi(src: &str) -> bool {
    src.starts_with("/dev/sd") || src.starts_with("/dev/block/sd")
}

fn role(dev: &str, point: &str) -> Role {
    if CARD_POINTS.contains(&point) && mmc(dev) {
        return Role::Card;
    }
    // 卡槽的挂载点永远不算 U 盘：卡位换成别的块设备时宁可报未知。
    if scsi(dev) && !CARD_POINTS.contains(&point)
        && USB_ROOTS.iter().any(|root| point.starts_with(root))
    {
        return Role::Usb;
    }
    Role::Other
}

impl Table {
    pub fn by_role(&self, role: Role) -> Option<&Entry> {
        self.entries.iter().find(|e| e.role == role)
    }

    pub fn card(&self) -> Option<&Entry> {
        self.by_role(Role::Card)
    }

    pub fn usb(&self) -> Option<&Entry> {
        self.by_role(Role::Usb)
    }

    pub fn mounted(&self, point: &str) -> bool {
        self.entries.iter().any(|e| e.point == point)
    }

    /// `guarded` 表示这次挂载由本机卡标识主动改成只读。未挂载返回 None。
    pub fn ro_reason(&self, role: Role, guarded: bool) -> Option<ReadOnly> {
        let entry = self.by_role(role)?;
        Some(match (entry.ro, guarded) {
            (false, _) => ReadOnly::Writable,
            (true, true) => ReadOnly::Guarded,
            (true, false) => ReadOnly::Kernel,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 用例取自 docs/hardware/drivers-r140.md 的六行对照表，修复后两处都应为真。
    #[test]
    fn usb_is_recognised_by_device_and_mount_point_together() {
        for point in [
            "/tmp/mass_storage/sda1",
            "/usr/data/mnt/udisk_0",
            "/mnt/usb",
            "/media/usb",
            "/run/media/disk",
        ] {
            let t = parse(&format!("/dev/sda1 {point} exfat rw 0 0\n"));
            let usb = t.usb().unwrap_or_else(|| panic!("{point} 未识别为 U 盘"));
            assert_eq!(usb.point, point);
            assert_eq!(t.card(), None);
        }
        let root = parse("/dev/mmcblk0p1 / ext4 rw 0 0\n");
        assert_eq!(root.usb(), None);
        assert_eq!(root.card(), None);
    }

    #[test]
    fn a_plain_directory_under_tmp_is_not_a_usb_stick() {
        // 只放开 /tmp/mass_storage/ 前缀，不放开整个 /tmp。
        let t = parse("/dev/sda1 /tmp/other exfat rw 0 0\n/tmpfs /tmp tmpfs rw 0 0\n");
        assert_eq!(t.usb(), None);
    }

    #[test]
    fn the_card_keeps_both_historical_points_and_needs_a_block_source() {
        let t = parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat ro 0 0\n");
        assert_eq!(t.card().map(|e| (e.point.as_str(), e.ro)), Some(("/data/mnt/sd_0", true)));
        let t = parse("/dev/block/mmcblk0p1 /usr/data/mnt/sd_0 vfat rw 0 0\n");
        assert_eq!(t.card().unwrap().point, "/usr/data/mnt/sd_0");
        // 同名目录但不是块设备，不当作卡。
        assert_eq!(parse("tmpfs /data/mnt/sd_0 tmpfs rw 0 0\n").card(), None);
        // 卡的点位上挂了别的块设备：不能当卡，也不能当 U 盘。
        let other = parse("/dev/sda1 /data/mnt/sd_0 exfat rw 0 0\n");
        assert_eq!((other.card(), other.usb()), (None, None));
    }

    #[test]
    fn escaped_spaces_and_short_lines_do_not_panic() {
        let t = parse("/dev/sda1 /media/USB\\040DISK exfat rw 0 0\nnonsense\n\n");
        assert_eq!(t.usb().unwrap().point, "/media/USB DISK");
        assert_eq!(t.entries.len(), 1);
    }

    #[test]
    fn read_only_reason_separates_guard_from_kernel() {
        let guarded = parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat ro 0 0\n");
        assert_eq!(guarded.ro_reason(Role::Card, true), Some(ReadOnly::Guarded));
        assert_eq!(guarded.ro_reason(Role::Card, false), Some(ReadOnly::Kernel));
        let rw = parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat rw 0 0\n");
        assert_eq!(rw.ro_reason(Role::Card, false), Some(ReadOnly::Writable));
        let none = parse("");
        assert!(none.ro_reason(Role::Card, true).is_none());
        assert!(!none.mounted("/data/mnt/sd_0"));
    }
}
