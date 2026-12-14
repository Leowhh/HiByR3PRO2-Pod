#!/bin/sh
# 构造独立异常样本目录（不碰真实曲库）。
set -e
D=/usr/data/r3dev/qa-samples
rm -rf "$D"
mkdir -p "$D/badcover"
# 0 字节
: > "$D/00-zero.mp3"
# 真文件截断
SRC=$(find /data/mnt/sd_0/MUSIC -name '*.mp3' | head -1)
head -c 65536 "$SRC" > "$D/01-trunc.mp3"
# 扩展名伪装：文本冒充 flac
printf 'this is not a flac file\n' > "$D/02-fake.flac"
# 正常文件（恢复用）
cp "$SRC" "$D/03-ok.mp3"
# 错误封面 + 正常音频
cp "$SRC" "$D/badcover/04-cover.mp3"
printf 'not a jpeg' > "$D/badcover/cover.jpg"
ls -l "$D" "$D/badcover"
