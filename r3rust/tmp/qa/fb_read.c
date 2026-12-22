/* Read the selected page via mmap even when the driver limits read() to
   the first page. Functional QA only, never a timing source. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include "fb_layout.h"
#include <stdio.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    int fd = open("/dev/fb0", O_RDONLY);
    struct fb_fix_screeninfo fix;
    struct fb_var_screeninfo v, after;
    if (fd < 0 || ioctl(fd, FBIOGET_FSCREENINFO, &fix)) {
        perror("framebuffer"); return 3;
    }
    const size_t size = FB_PAGE_BYTES;
    if (ioctl(fd, FBIOGET_VSCREENINFO, &v) || !fb_layout_ok(&fix, &v)) return 4;
    const unsigned char *map = mmap(NULL, 2 * size, PROT_READ, MAP_SHARED, fd, 0);
    if (map == MAP_FAILED) { perror("mmap"); return 5; }
    unsigned char *pixels = malloc(size);
    if (!pixels) return 6;
    for (int attempt = 0; attempt < 5; ++attempt) {
        struct timespec ts;
        if (clock_gettime(CLOCK_MONOTONIC, &ts)) return 7;
        __builtin_memcpy(pixels, map + v.yoffset * fix.line_length, size);
        if (ioctl(fd, FBIOGET_VSCREENINFO, &after) || !fb_layout_ok(&fix, &after)) return 8;
        if (after.yoffset != v.yoffset) { v = after; continue; }
        FILE *out = fopen(argv[1], "wb");
        if (!out || fwrite(pixels, 1, size, out) != size || fclose(out)) return 9;
        printf("FB_CAPTURE y=%u mono_us=%llu bytes=%zu\n", v.yoffset,
               (unsigned long long)ts.tv_sec * 1000000ULL + ts.tv_nsec / 1000, size);
        return 0;
    }
    return 10;
}
