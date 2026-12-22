//! Read-only board attributes and command output.



pub(crate) fn read_trim(p: &str) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
}

pub(crate) fn read_i64(p: &str) -> Option<i64> {
    read_trim(p)?.parse().ok()
}

pub(crate) fn cmd_out(prog: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(prog).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Background helpers must never outrank the UI on this single-core SoC.
pub(crate) fn background_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

