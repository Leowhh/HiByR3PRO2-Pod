// 把 minimp3（CC0 单头文件 MP3 解码器）和 5 段均衡器静态链进二进制。
// 整个 Rust 工具链是 soft-float ABI，浮点全走软件模拟（实测 2 MFLOP/s），
// 所以 C 这边用 -mhard-float 走 SoC 的 FPU（实测 ~58 MFLOP/s）。
// 两个 C 文件都不调用 libm，ABI 混用安全（软浮点 libm 的浮点参数在硬浮点
// 调用约定下是错的，这是不能碰 libm 的真正原因）。
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let (release, build) = version.split_once('+').expect("expected x.y.z+build");
    build.parse::<u32>().expect("numeric build number");
    println!("cargo:rustc-env=R3_SYSTEM_VERSION={release}.{build}");
    println!("cargo:rerun-if-changed=native/r3eq/kernel.inc");
    println!("cargo:rerun-if-changed=native/r3eq/headroom.inc");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=CC_mipsel_unknown_linux_musl");
    let target = env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-check-cfg=cfg(r3_native_blend)");
    println!("cargo:rustc-check-cfg=cfg(r3_native_glyph)");
    if target != "mipsel-unknown-linux-musl" {
        if target.contains("linux") && env::var("HOST")==Ok(target.clone()){
            build_blend(&out, "cc", "ar", false);
            build_glyph(&out, "cc", "ar", false);
            println!("cargo:rerun-if-changed=native/minimp3/r3_mp3.c");
            println!("cargo:rerun-if-changed=native/minimp3/minimp3.h");
            run(Command::new("cc").args(["-O2","-c","native/minimp3/r3_mp3.c","-o"]).arg(out.join("mp3.o")));
            run(Command::new("ar").arg("rcs").arg(out.join("libminimp3.a")).arg(out.join("mp3.o")));
            println!("cargo:rustc-link-search=native={}",out.display());
            println!("cargo:rustc-link-lib=static=minimp3");
            println!("cargo:rerun-if-changed=native/r3eq/r3_eq.c");
            run(Command::new("cc").args(["-O3","-c","native/r3eq/r3_eq.c","-o"]).arg(out.join("eq.o")));
            run(Command::new("ar").arg("rcs").arg(out.join("libr3eq.a")).arg(out.join("eq.o")));
            println!("cargo:rustc-link-lib=static=r3eq");
        }
        return;
    }
    let cc = env::var("CC_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-gcc".to_string());
    let ar = env::var("AR_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-ar".to_string());
    build_blend(&out, &cc, &ar, true);
    build_glyph(&out, &cc, &ar, true);
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("native/minimp3");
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

    let eqdir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("native/r3eq");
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

// Isolate the small integer compositor from the hard-float audio kernels.
fn build_blend(out: &std::path::Path, cc: &str, ar: &str, mips: bool) {
    let mut compiler = Command::new(cc);
    if mips {
        // Scheduling before register allocation spills the unrolled loop
        // on the X1600 toolchain. Keep the normal post-allocation pass.
        compiler.args(["-march=mips32r2", "-msoft-float", "-fno-schedule-insns"]);
    }
    println!("cargo:rerun-if-changed=native/graphics/blend.c");
    run(compiler.args(["-std=c99", "-O3", "-Wall", "-c", "native/graphics/blend.c", "-o"])
        .arg(out.join("blend.o")));
    run(Command::new(ar).arg("rcs").arg(out.join("libr3blend.a")).arg(out.join("blend.o")));
    println!("cargo:rustc-link-lib=static=r3blend");
    println!("cargo:rustc-cfg=r3_native_blend");
}

// Like the audio kernels, only pass pointers and integers over the soft/hard
// float boundary. No calls into the soft-float libm, and no fused rounding.
fn build_glyph(out: &std::path::Path, cc: &str, ar: &str, mips: bool) {
    let mut compiler = Command::new(cc);
    if mips {
        compiler.args(["-march=mips32r2", "-mhard-float"]);
    }
    println!("cargo:rerun-if-changed=native/graphics/glyph.c");
    run(compiler.args(["-std=c99", "-O3", "-Wall", "-fno-math-errno", "-ffp-contract=off",
                       "-c", "native/graphics/glyph.c", "-o"]).arg(out.join("glyph.o")));
    run(Command::new(ar).arg("rcs").arg(out.join("libr3glyph.a")).arg(out.join("glyph.o")));
    println!("cargo:rustc-link-lib=static=r3glyph");
    println!("cargo:rustc-cfg=r3_native_glyph");
}

fn run(c: &mut Command) {
    let status = c
        .status()
        .unwrap_or_else(|e| panic!("failed to spawn {:?}: {}", c, e));
    assert!(status.success(), "command failed: {:?}", c);
}
