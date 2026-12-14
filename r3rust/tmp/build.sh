#!/bin/sh
# 交叉编译：ustc 镜像当前不可用，临时改用清华 sparse 源；
# CARGO_HOME 落在 /in/tmp/cargo-home 以便复用已下载的 crate。
export CARGO_HOME=/in/tmp/cargo-home
mkdir -p "$CARGO_HOME"
cp /usr/local/cargo/config.toml "$CARGO_HOME/config.toml"
cd /in/player || exit 1
cargo build -Z build-std=std,panic_abort --release --target mipsel-unknown-linux-musl \
  --config 'source.crates-io.replace-with="tuna"' \
  --config 'source.tuna.registry="sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/"' \
  > /in/out/cross-build.log 2>&1
code=$?
echo "EXIT=$code"
tail -25 /in/out/cross-build.log
exit "$code"
