#!/bin/sh
# x86 预览渲染：把设备字库挂到 /usr/resource/fonts，输出 PPM 到 /in/out/preview。
export CARGO_HOME=/in/tmp/cargo-home
export R3_FONT=/usr/resource/fonts/default.otf
export R3_OUT=/in/out/preview
mkdir -p /usr/resource/fonts
cd /in/player || exit 1
cargo run --release --bin render \
  --config 'source.crates-io.replace-with="tuna"' \
  --config 'source.tuna.registry="sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/"' \
  > /in/out/render.log 2>&1
echo "EXIT=$?"
tail -6 /in/out/render.log
ls /in/out/preview | wc -l
