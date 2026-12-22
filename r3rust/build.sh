#!/bin/sh
# Run from the host, or use "sh /in/build.sh player" inside the build image.
set -eu
cd "$(dirname "$0")"
[ "$#" -le 1 ] || { echo "usage: $0 [hello|player|rgb666]" >&2; exit 2; }
case "${1:-player}" in
    hello) crate=hello; bin=hello; out=/in/out/hello ;;
    player|rgb666) crate=player; bin=r3player; out=/in/out/rgb666/r3player666 ;;
    *) echo "usage: $0 [hello|player|rgb666]" >&2; exit 2 ;;
esac

if [ "${R3_IN_CONTAINER:-0}" != 1 ] && [ "$(pwd -P)" != /in ]; then
    root=$(pwd -P)
    case "$(uname -s)" in MINGW*|MSYS*) root=$(pwd -W) ;; esac
    MSYS_NO_PATHCONV=1 docker run --rm --platform linux/amd64 \
        -e R3_IN_CONTAINER=1 -v "$root:/in" r3rust sh /in/build.sh "${1:-player}"
    exit
fi

# Always use the canonical crate. Host tools like render must not be cross-built.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/in/$crate/target}"
target=mipsel-unknown-linux-musl
mkdir -p "$(dirname "$out")"
cd "/in/$crate"
cargo build -Z build-std=std,panic_abort --locked --release --bin "$bin" --target "$target"
exe="$CARGO_TARGET_DIR/$target/release/$bin"
if [ "$crate" = player ]; then
    grep -aFq LYRA_R3PROII_XRGB8888_V1 "$exe" || { echo "missing RGB666 build marker" >&2; exit 1; }
fi
cp "$exe" "$out"
ls -l "$out"
