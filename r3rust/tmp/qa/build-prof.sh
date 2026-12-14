#!/bin/sh
set -eu
export CARGO_HOME=/in/tmp/cargo-home
mkdir -p "$CARGO_HOME"
cp /usr/local/cargo/config.toml "$CARGO_HOME/config.toml"
cd /in/tmp/qa/c13-prof/player
export CARGO_TARGET_DIR=/in/player/target
cargo build --bin r3player -Z build-std=std,panic_abort --release --target mipsel-unknown-linux-musl \
  --manifest-path /in/player/Cargo.toml \
  --config 'source.crates-io.replace-with="tuna"' \
  --config 'source.tuna.registry="sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/"'
