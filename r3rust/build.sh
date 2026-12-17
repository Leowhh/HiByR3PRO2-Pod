#!/bin/sh
# Run from the host, or use "sh /in/build.sh player" inside the build image.
set -eu
cd "$(dirname "$0")"
case "${1:-player}" in
    hello)  crate=hello;  bin=hello ;;
    player) crate=player; bin=r3player ;;
    *) echo "usage: $0 [hello|player]" >&2; exit 2 ;;
esac

if [ "${R3_IN_CONTAINER:-0}" != 1 ] && [ "$(pwd -P)" != /in ]; then
    root=$(pwd -P)
    case "$(uname -s)" in MINGW*|MSYS*) root=$(pwd -W) ;; esac
    MSYS_NO_PATHCONV=1 docker run --rm --platform linux/amd64 \
        -e R3_IN_CONTAINER=1 -v "$root:/in" r3rust sh /in/build.sh "$crate"
    exit
fi

# Always use the canonical crate. Host tools like render must not be cross-built.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/in/$crate/target}"
target=mipsel-unknown-linux-musl
mkdir -p /in/out
cd "/in/$crate"
cargo build -Z build-std=std,panic_abort --locked --release --bin "$bin" --target "$target"
cp "$CARGO_TARGET_DIR/$target/release/$bin" "/in/out/$bin"
ls -l "/in/out/$bin"
