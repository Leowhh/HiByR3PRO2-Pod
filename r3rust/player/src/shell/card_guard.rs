//! Never use a path from a recovery record as a scan filter. The optional
//! device-local CID only controls the mount mode, independently of enumeration.
use std::{
    ffi::OsString,
    fs::{self, DirEntry},
    io::{self, ErrorKind},
    path::Path,
    time::{Duration, Instant},
};

pub fn read_only(device: &str) -> bool {
    let disk = match device.trim_start_matches("/dev/") {
        "mmcblk0p1" | "mmcblk0" => "mmcblk0",
        "mmcblk1p1" | "mmcblk1" => "mmcblk1",
        _ => return false,
    };
    let Ok(text) = crate::services::storage::read(crate::services::storage::CARD_GUARD) else {return false};
    let cid = fs::read_to_string(format!("/sys/block/{disk}/device/cid")).unwrap_or_default();
    protects(&text, cid.trim())
}
fn protects(text: &str, cid: &str) -> bool {
    // r131 used a second line. Ignore it even on upgrades without migration.
    let id = text.lines().next().unwrap_or_default();
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
        && (cid.is_empty() || id.eq_ignore_ascii_case(cid))
}

// Collect just one level on a worker. Don't stat, open or enqueue children
// before the whole directory passes validation. readdir may return junk
// indefinitely without ever reporting a kernel error.
const MAX_ITEMS: usize = 65536;
const MAX_BYTES: usize = 3 * 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(8);
pub(crate) type Item = (OsString, DirEntry);

fn validate<T>(
    items: impl Iterator<Item = io::Result<(OsString,T)>>,
    root: bool,
    seen: &mut usize,
    mut bytes: usize,
    max: usize,
    deadline: Instant,
) -> io::Result<Vec<(OsString,T)>> {
    let mut entries = Vec::new();
    let mut invalid = 0;
    for (n, item) in items.enumerate() {
        *seen += 1;
        if n >= max || Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        let (name, item) = item?;
        if name.to_str().is_none_or(|s| s.is_empty() || s.chars().any(|c| {
            c.is_control() || matches!(c, '?' | '*' | '<' | '>' | '|' | '\\' | '"' | ':')
        })) {
            invalid += 1;
            if root && invalid <= 3 {continue}
            return Err(ErrorKind::InvalidData.into());
        }
        bytes = bytes.checked_sub(128 + 2 * name.len()).ok_or(ErrorKind::OutOfMemory)?;
        entries.push((name,item));
        if *seen % 128 == 0 { std::thread::sleep(Duration::from_millis(1)); }
    }
    entries.sort_unstable_by(|a,b| a.0.cmp(&b.0));
    if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(entries)
}
pub(crate) fn entries(path: &Path, root: bool, seen: &mut usize) -> io::Result<Vec<Item>> {
    let deadline = Instant::now() + MAX_TIME;
    let items = fs::read_dir(path)?.map(|entry| entry.map(|e| (e.file_name(),e)));
    validate(items, root, seen, MAX_BYTES, MAX_ITEMS, deadline)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_never_filters_a_directory() {
        let id = "123456789abcdef0123456789abcdef0";
        assert!(protects(&format!("{id}\nMusic\n"),id));
        assert!(protects(id,id));
        assert!(!protects(id,"ffffffffffffffffffffffffffffffff"));
        assert!(!protects("bad",""));
    }
    #[test]
    fn fail_closed_before_following_children() {
        let check = |names: &[&str], root| validate(
            names.iter().map(|s| Ok((OsString::from(s),()))), root,
            &mut 0, MAX_BYTES, MAX_ITEMS, Instant::now()+MAX_TIME);
        assert!(check(&["song","x","song"],false).is_err());
        assert!(check(&["song","bad?name"],false).is_err());
        assert_eq!(check(&["song","bad?name","曲目"],true).unwrap().len(),2);
        assert!(check(&["a?","b?","c?","d?"],true).is_err());
        let mut seen = 0;
        let endless = || (0..).map(|i| Ok((OsString::from(i.to_string()),())));
        assert_eq!(validate(endless(),false,&mut seen,MAX_BYTES,10,Instant::now()+MAX_TIME).unwrap_err().kind(), ErrorKind::TimedOut);
        assert_eq!(seen,11);
        assert!(validate(endless(),false,&mut 0,100,MAX_ITEMS,Instant::now()+MAX_TIME).is_err());
        assert!(validate(endless(),false,&mut 0,MAX_BYTES,MAX_ITEMS,Instant::now()).is_err());
        let fault = [Ok(("a".into(),())),Err(ErrorKind::InvalidData.into())];
        assert!(validate(fault.into_iter(),false,&mut 0,MAX_BYTES,MAX_ITEMS,Instant::now()+MAX_TIME).is_err());
    }
}
