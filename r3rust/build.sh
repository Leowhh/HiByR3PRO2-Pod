#!/bin/sh
# Cross-build a Rust crate for the HiBy R3 PRO II (mipsel-unknown-linux-musl,
# soft-float) inside the r3rust image. Result is copied to ./out/.
# Usage: ./build.sh [hello|player]
set -e
cd "$(dirname "$0")"

case "${1:-player}" in
    hello)  crate=hello;  bin=hello ;;
    player) crate=player; bin=r3player ;;
    *) echo "usage: $0 [hello|player]" >&2; exit 2 ;;
esac

mkdir -p out
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/in" r3rust sh -c "
    cd /in/$crate &&
    cargo build -Z build-std=std,panic_abort --release \
        --target mipsel-unknown-linux-musl &&
    cp target/mipsel-unknown-linux-musl/release/$bin /in/out/
"
ls -l "out/$bin"
