// 把 minimp3（CC0 单头文件 MP3 解码器）和 5 段均衡器静态链进二进制。
// 整个 Rust 工具链是 soft-float ABI，浮点全走软件模拟（实测 2 MFLOP/s），
// 所以 C 这边用 -mhard-float 走 SoC 的 FPU（实测 ~58 MFLOP/s）。
// 两个 C 文件都不调用 libm，ABI 混用安全（软浮点 libm 的浮点参数在硬浮点
// 调用约定下是错的，这是不能碰 libm 的真正原因）。
use std::env;
use std::path::PathBuf;
use std::process::Command;

#[allow(dead_code)]
#[path = "src/canvas.rs"]
mod canvas;
#[path = "src/shell/artwork.rs"]
mod artwork;

fn pack(pixels: &[u16]) -> Vec<u8> {
    // A deterministic first-use palette. Future artwork with more colours
    // uses the runtime renderer instead of losing any RGB565 precision.
    let mut colors = std::collections::BTreeMap::<u16, u8>::new();
    let mut encoded = vec![0; 512];
    let (pairs, tail) = pixels.as_chunks::<2>();
    if !tail.is_empty() { return vec![]; }
    for group in pairs.chunk_by(|a, b| a == b) {
        for &color in &group[0] {
            if !colors.contains_key(&color) {
                let i = colors.len();
                if i >= 256 { return vec![]; }
                encoded[2*i..2*i+2].copy_from_slice(&color.to_le_bytes());
                colors.insert(color, i as u8);
            }
        }
        for run in group.chunks(255) {
            let [a, b] = run[0];
            encoded.extend_from_slice(&[run.len() as u8, colors[&a], colors[&b]]);
        }
    }
    encoded
}

fn prepare_art(out: &std::path::Path) {
    println!("cargo:rerun-if-changed=src/canvas.rs");
    println!("cargo:rerun-if-changed=src/shell/artwork.rs");
    println!("cargo:rustc-check-cfg=cfg(r3_prepared_art)");
    println!("cargo:rustc-cfg=r3_prepared_art");
    let mut index = String::from("const PACKED_ART: &[&[u8]] = &[\n");
    for size in artwork::SIZES {
        for id in 0..artwork::VARIANTS {
            let style = artwork::art_style_for_hash(id as u32);
            let pixels = artwork::render_style(style, size, size, false);
            let name = format!("art-{style}-{size}.bin");
            std::fs::write(out.join(&name), pack(&pixels)).unwrap();
            index.push_str(&format!("    include_bytes!({name:?}),\n"));
        }
    }
    index.push_str("];\n");
    std::fs::write(out.join("art_index.rs"), index).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let (release, build) = version.split_once('+').expect("expected x.y.z+build");
    build.parse::<u32>().expect("numeric build number");
    println!("cargo:rustc-env=R3_SYSTEM_VERSION={release}.{build}");
    println!("cargo:rerun-if-changed=r3eq/kernel.inc");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    prepare_art(&out);
    println!("cargo:rerun-if-env-changed=CC_mipsel_unknown_linux_musl");
    let target = env::var("TARGET").unwrap_or_default();
    if target != "mipsel-unknown-linux-musl" {
        if target.contains("linux") && env::var("HOST")==Ok(target.clone()){
            println!("cargo:rerun-if-changed=minimp3/r3_mp3.c");
            println!("cargo:rerun-if-changed=minimp3/minimp3.h");
            run(Command::new("cc").args(["-O2","-c","minimp3/r3_mp3.c","-o"]).arg(out.join("mp3.o")));
            run(Command::new("ar").arg("rcs").arg(out.join("libminimp3.a")).arg(out.join("mp3.o")));
            println!("cargo:rustc-link-search=native={}",out.display());
            println!("cargo:rustc-link-lib=static=minimp3");
        }
        return;
    }
    let cc = env::var("CC_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-gcc".to_string());
    let ar = env::var("AR_mipsel_unknown_linux_musl")
        .unwrap_or_else(|_| "mipsel-linux-muslsf-ar".to_string());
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
