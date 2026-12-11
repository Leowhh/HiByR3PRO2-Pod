#!/bin/sh
# 交叉编译镜像里跑 x86 预览渲染（宿主侧看图用，不下发设备）。
export CARGO_HOME=/in/tmp/cargo-home
cd /in/player || exit 1
cargo run --release --bin render \
  --config 'source.crates-io.replace-with="tuna"' \
  --config 'source.tuna.registry="sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/"' \
  > /in/out/render.log 2>&1
echo "EXIT=$?"
tail -8 /in/out/render.log
