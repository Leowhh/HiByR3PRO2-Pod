#!/bin/sh
# 宿主侧 CUE 测试：无依赖小 crate，容器内 x86 构建直接跑。
export CARGO_HOME=/in/tmp/cargo-home
cd /in/tmp/qa/cue-harness || exit 1
cargo test > /in/out/qa-cargo-test.log 2>&1
echo "EXIT=$?"
grep -n -E '^(test |running |failures:|test result:|error(\[|:))' /in/out/qa-cargo-test.log | tail -80
