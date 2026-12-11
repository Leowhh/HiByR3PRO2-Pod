FROM alpine:3.20
RUN apk add --no-cache curl xz bash file make
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH \
    RUSTUP_DIST_SERVER=https://mirrors.ustc.edu.cn/rust-static \
    RUSTUP_UPDATE_ROOT=https://mirrors.ustc.edu.cn/rust-static/rustup
RUN curl -sSf --retry 5 --retry-all-errors \
        "$RUSTUP_UPDATE_ROOT/dist/x86_64-unknown-linux-musl/rustup-init" -o /tmp/rustup-init \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --default-toolchain nightly --profile minimal --no-modify-path \
 && rm /tmp/rustup-init \
 && rustup component add rust-src
# crates.io is unreachable here; use the USTC sparse mirror for std's own deps.
# No host cc exists on Alpine, so link host binaries (build scripts, proc
# macros) with rust's bundled rust-lld plus the self-contained musl libs.
RUN mkdir -p /usr/local/cargo && printf '%s\n' \
      '[source.crates-io]' \
      'replace-with = "ustc"' \
      '' \
      '[source.ustc]' \
      'registry = "sparse+https://mirrors.ustc.edu.cn/crates.io-index/"' \
      '' \
      '[target.x86_64-unknown-linux-musl]' \
      'linker = "rust-lld"' \
      'rustflags = ["-C", "link-self-contained=yes"]' \
      > /usr/local/cargo/config.toml
# cc crate needs a cross C compiler for compiler_builtins' C parts.
ENV CC_mipsel_unknown_linux_musl=mipsel-linux-muslsf-gcc \
    AR_mipsel_unknown_linux_musl=mipsel-linux-muslsf-ar \
    RANLIB_mipsel_unknown_linux_musl=mipsel-linux-muslsf-ranlib
# Reuse the MUSL soft-float toolchain already built into the r3tool image.
COPY --from=r3tool:latest /opt/mipsel-linux-muslsf-cross /opt/mipsel-linux-muslsf-cross
# Static musl links want -lunwind; the toolchain ships libgcc_eh.a which
# provides the same _Unwind_* entry points.
RUN L=/opt/mipsel-linux-muslsf-cross \
 && cp "$(find $L -name libgcc_eh.a | head -1)" $L/mipsel-linux-muslsf/lib/libunwind.a
# Static alsa-lib built with the same soft-float musl toolchain: the device's
# own libasound is glibc and cannot be linked into a static musl binary.
# The Debian source tarball is used because it ships a pre-generated configure.
RUN export PATH=/opt/mipsel-linux-muslsf-cross/bin:$PATH \
 && curl -fsSL --retry 3 -o /tmp/alsa.tbz2 \
        https://mirrors.tuna.tsinghua.edu.cn/debian/pool/main/a/alsa-lib/alsa-lib_1.2.14.orig.tar.bz2 \
 && mkdir -p /tmp/alsa && tar -xjf /tmp/alsa.tbz2 -C /tmp/alsa \
 && cd /tmp/alsa/alsa-lib-1.2.14 \
 && CC=mipsel-linux-muslsf-gcc CFLAGS="-O2 -march=mips32r2 -msoft-float" \
      ./configure --host=mipsel-linux-muslsf --disable-shared --enable-static \
        --disable-python --disable-ucm --disable-topology --disable-alisp \
        --prefix=/usr \
 && make -j"$(nproc)" \
 && make install \
 && rm -rf /tmp/alsa /tmp/alsa.tbz2
# rustup's musl-host cargo/rustc need libgcc_s.so.1 (unwinder). Alpine's apk
# source is unreachable from here, so take the musl libgcc from another image.
COPY --from=node:20-alpine /usr/lib/libgcc_s.so.1 /usr/lib/libgcc_s.so.1
ENV PATH=/opt/mipsel-linux-muslsf-cross/bin:/usr/local/cargo/bin:$PATH
WORKDIR /in
