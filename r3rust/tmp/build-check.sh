#!/bin/sh
# 编译并只挑出错误/结果行；完整日志见 r3rust/out/cross-build.log
sh /in/tmp/build.sh > /in/tmp/build-check.log 2>&1
grep -n -E '^error|EXIT=' /in/tmp/build-check.log | head -20
grep -n -B2 -A14 '^error\[' /in/out/cross-build.log | head -150
