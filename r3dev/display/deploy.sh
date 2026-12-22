#!/bin/sh
# Host-side player update for the single-mode LYRA OS image.
set -eu
export LC_ALL=C MSYS_NO_PATHCONV=1
fail() { echo "$*" >&2; exit 1; }
[ "$#" -eq 1 ] && [ -n "$1" ] || fail '用法：sh r3dev/display/deploy.sh "$SERIAL"'
serial=$1
case "$serial" in -*|*[!a-zA-Z0-9_.-]*) fail '请指定 USB 播放器的 ADB 序列号' ;; esac
cd "$(dirname "$0")/../.."
bin=r3rust/out/rgb666/r3player666
[ -f "$bin" ] && [ ! -L "$bin" ] || fail '请先执行 sh r3rust/build.sh rgb666'

# ELF32, little-endian, ET_EXEC, EM_MIPS. The format marker distinguishes
# the XRGB build from the old player built for the same CPU.
header=$(od -An -tx1 -N20 "$bin" | tr -d '[:space:]')
case "$header" in
    7f454c46010101??????????????????02000800) ;;
    *) fail '文件不是 MIPS 小端 32 位可执行程序' ;;
esac
grep -aFq LYRA_R3PROII_XRGB8888_V1 "$bin" || fail '未找到 LYRA RGB666 构建标识'
bytes=$(wc -c < "$bin" | tr -d '[:space:]')
if command -v sha256sum >/dev/null; then
    digest=$(sha256sum "$bin")
else
    digest=$(shasum -a 256 "$bin")
fi
sha=${digest%% *}
case "$sha" in *[!0-9a-f]*) fail 'SHA-256 格式错误' ;; esac
[ "${#sha}" -eq 64 ] || fail 'SHA-256 长度错误'

# Old adbd may hide the remote exit status and return CRLF.
device() { "${ADB:-adb}" -s "$serial" "$@"; }
expect() {
    response=$(device shell "/usr/bin/lyra-display $1") || fail 'ADB 通信失败'
    printf '%s\n' "$response" | tr -d '\r' | grep -Fxq "$2" ||
        fail "设备未确认 $2 ($response)"
}
expect status platform=lyra-r3proii-rgb666-v1
expect "prepare $bytes" "ready=$bytes"
device push "$bin" /usr/data/lyra666/r3player.new
expect "install $sha" "installed=$sha"
echo "播放器更新已校验并安装，SHA-256 $sha"
echo '当前进程保持运行，下次正常重启生效。'
