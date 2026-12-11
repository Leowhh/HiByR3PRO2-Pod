// 把 minimp3（CC0 单头文件 MP3 解码器）和 5 段均衡器静态链进二进制。
// 整个 Rust 工具链是 soft-float ABI，浮点全走软件模拟（实测 2 MFLOP/s），
// 所以 C 这边用 -mhard-float 走 SoC 的 FPU（实测 ~58 MFLOP/s）。
// 两个 C 文件都不调用 libm，ABI 混用安全（软浮点 libm 的浮点参数在硬浮点
// 调用约定下是错的，这是不能碰 libm 的真正原因）。
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=CC_mipsel_unknown_linux_musl");
    let target = env::var("TARGET").unwrap_or_default();
    if target != "mipsel-unknown-linux-musl" {
        return;
    }
    let cc = env::var("CC_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-gcc".to_string());
    let ar = env::var("AR_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-ar".to_string());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("minimp3");
    let obj = out.join("r3_mp3.o");
    let lib = out.join("libminimp3.a");
    run(Command::new(&cc)
        .current_dir(&dir)
        .args([
            "-O3",
            "-march=mips32r2",
            "-mhard-float",
            "-fomit-frame-pointer",
            "-Wall",
            "-c",
        ])
        .arg("r3_mp3.c")
        .arg("-o")
        .arg(&obj));
    let _ = std::fs::remove_file(&lib);
    run(Command::new(&ar).arg("rcs").arg(&lib).arg(&obj));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=minimp3");
    println!("cargo:rerun-if-changed={}", dir.join("r3_mp3.c").display());
    println!("cargo:rerun-if-changed={}", dir.join("minimp3.h").display());

    let eqdir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("r3eq");
    let eqobj = out.join("r3_eq.o");
    let eqlib = out.join("libr3eq.a");
    run(Command::new(&cc)
        .current_dir(&eqdir)
        .args([
            "-O3",
            "-march=mips32r2",
            "-mhard-float",
            "-fomit-frame-pointer",
            "-Wall",
            "-c",
        ])
        .arg("r3_eq.c")
        .arg("-o")
        .arg(&eqobj));
    let _ = std::fs::remove_file(&eqlib);
    run(Command::new(&ar).arg("rcs").arg(&eqlib).arg(&eqobj));
    println!("cargo:rustc-link-lib=static=r3eq");
    println!("cargo:rerun-if-changed={}", eqdir.join("r3_eq.c").display());
}

fn run(c: &mut Command) {
    let status = c
        .status()
        .unwrap_or_else(|e| panic!("failed to spawn {:?}: {}", c, e));
    assert!(status.success(), "command failed: {:?}", c);
}
