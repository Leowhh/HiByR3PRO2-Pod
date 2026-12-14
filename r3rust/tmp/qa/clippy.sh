#!/bin/sh
# 容器内 cargo clippy（只做检查，不链接，因此不需要 libasound）。
export CARGO_HOME=/in/tmp/cargo-home
cd /in/player || exit 1
cargo clippy --bin r3player --config 'source.crates-io.replace-with="tuna"' \
  --config 'source.tuna.registry="sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/"' \
  > /in/out/qa-clippy.log 2>&1
echo "EXIT=$?"
grep -c '^warning' /in/out/qa-clippy.log
grep -n -E '^(error|warning: unused|warning: this|warning: very)' /in/out/qa-clippy.log | head -20
