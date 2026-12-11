FROM alpine:3.20
RUN apk add --no-cache curl xz file make bzip2 pkgconf
# muslsf = MIPS32r2 little-endian, soft-float, static-friendly
RUN curl -fsSL https://musl.cc/mipsel-linux-muslsf-cross.tgz -o /tmp/tc.tgz \
 && tar -xzf /tmp/tc.tgz -C /opt \
 && rm /tmp/tc.tgz
ENV PATH=/opt/mipsel-linux-muslsf-cross/bin:$PATH
# Static alsa-lib for the player (mixer + PCM API).
RUN curl -fsSL https://www.alsa-project.org/files/pub/lib/alsa-lib-1.2.11.tar.bz2 -o /tmp/alsa.tbz2 \
 && tar -xjf /tmp/alsa.tbz2 -C /tmp \
 && cd /tmp/alsa-lib-1.2.11 \
 && CC=mipsel-linux-muslsf-gcc ./configure --host=mipsel-linux-muslsf \
        --disable-shared --enable-static --disable-python --prefix=/opt/alsa \
 && make -j"$(nproc)" \
 && make install \
 && rm -rf /tmp/alsa-lib-1.2.11 /tmp/alsa.tbz2
WORKDIR /in
