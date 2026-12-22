//! Offline PPM scene renderer. See the shared preview module for invocation.
#[cfg(not(target_arch = "mips"))]
fn main() {
    r3player::preview::render();
}

#[cfg(target_arch = "mips")]
fn main() {
    eprintln!("render requires a host build");
    std::process::exit(2);
}
