/* R3 diagnostic. Run between QA instances only. No mode/timing changes,
   no redraw inside the loop, no writes to visible pixels, no per-flip I/O. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include "fb_layout.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#define N 620

static unsigned long long now_us(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) exit(2);
    return (unsigned long long)ts.tv_sec*1000000 + ts.tv_nsec/1000;
}

int main(void) {
    int fd = open("/dev/fb0", O_RDWR);
    struct fb_fix_screeninfo fix;
    struct fb_var_screeninfo var, check;
    if (fd < 0 || ioctl(fd, FBIOGET_FSCREENINFO, &fix) ||
        ioctl(fd, FBIOGET_VSCREENINFO, &var)) return 3;
    const size_t size = FB_PAGE_BYTES;
    if (!fb_layout_ok(&fix, &var)) return 4;
    unsigned char *base = mmap(NULL, 2 * size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (base == MAP_FAILED) return 5;
    unsigned origin = var.yoffset;
    unsigned char *back = base + (FB_HEIGHT - origin) * FB_STRIDE;
    unsigned char *saved = malloc(size);
    if (!saved) return 6;
    unsigned long long start[N], end[N];
    memset(start, 0, sizeof start);
    memset(end, 0, sizeof end);
    memcpy(saved, back, size);
    memcpy(back, base + origin * FB_STRIDE, size);
    int i;
    for (i=0; i<N; ++i) {
        var.yoffset = FB_HEIGHT - var.yoffset;
        start[i] = now_us();
        if (ioctl(fd, FBIOPAN_DISPLAY, &var) < 0) break;
        end[i] = now_us();
    }
    var.yoffset = origin;
    if (i!=N && ioctl(fd, FBIOPAN_DISPLAY, &var)) return 7;
    if (ioctl(fd, FBIOGET_VSCREENINFO, &check) || !fb_layout_ok(&fix, &check) ||
        check.yoffset != origin) return 8;
    /* Let the last submitted page start scanning before restoring the unused buffer. */
    struct timespec grace = {0, 50000000};
    nanosleep(&grace,NULL);
    memcpy(back, saved, size);
    fprintf(stderr, "flips=%d pan=%u pixclock=%u htotal=%u vtotal=%u\n", i, origin,
            check.pixclock,check.xres+check.left_margin+check.right_margin+check.hsync_len,
            check.yres+check.upper_margin+check.lower_margin+check.vsync_len);
    if (i != N) return 9;
    puts("seq,yoffset,start_us,return_us,pan_us,interval_us");
    for (i=0;i<N;++i) {
        printf("%d,%u,%llu,%llu,%llu,%llu\n",i,(i%2?origin:FB_HEIGHT-origin),
               start[i],end[i],end[i]-start[i],i?end[i]-end[i-1]:0);
    }
    return 0;
}
