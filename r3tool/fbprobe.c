/* fbprobe: print framebuffer info, optionally draw RGB565 bars with page flipping,
 * then stream touch/button events from /dev/input/event* until killed. */
#include <errno.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <linux/input.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/select.h>
#include <unistd.h>

int main(int argc, char **argv)
{
    int draw = argc > 1 && strcmp(argv[1], "draw") == 0;
    int fd = open("/dev/fb0", O_RDWR);
    if (fd < 0) { perror("open /dev/fb0"); return 1; }

    struct fb_var_screeninfo v;
    struct fb_fix_screeninfo f;
    if (ioctl(fd, FBIOGET_VSCREENINFO, &v) || ioctl(fd, FBIOGET_FSCREENINFO, &f)) {
        perror("fb ioctl");
        return 1;
    }
    printf("fb: %ux%u visible, %ux%u virtual, %u bpp, stride %u, smem %u\n",
           v.xres, v.yres, v.xres_virtual, v.yres_virtual, v.bits_per_pixel,
           f.line_length, f.smem_len);
    printf("fb: rgba %u/%u %u/%u %u/%u, pan yoffset=%u\n",
           v.red.offset, v.red.length, v.green.offset, v.green.length,
           v.blue.offset, v.blue.length, v.yoffset);
    fflush(stdout);

    unsigned char *map = NULL;
    if (draw) {
        map = mmap(NULL, f.smem_len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if (map == MAP_FAILED) { perror("mmap"); return 1; }

        size_t screensz = (size_t)f.line_length * v.yres;
        static const unsigned short colors[6] = {
            0xf800, 0x07e0, 0x001f, 0xffe0, 0x07ff, 0xf81f
        };
        for (int buf = 0; buf < 2; buf++) {
            unsigned char *base = map + buf * screensz;
            for (unsigned y = 0; y < v.yres; y++) {
                unsigned short *row = (unsigned short *)(base + (size_t)y * f.line_length);
                for (unsigned x = 0; x < v.xres; x++)
                    row[x] = colors[(x * 6) / v.xres];
            }
        }
        v.yoffset = 0;
        printf("pan 0: %d\n", ioctl(fd, FBIOPAN_DISPLAY, &v));
        sleep(2);
        v.yoffset = v.yres;
        printf("pan %u: %d\n", v.yres, ioctl(fd, FBIOPAN_DISPLAY, &v));
        sleep(2);
        v.yoffset = 0;
        printf("pan 0: %d\n", ioctl(fd, FBIOPAN_DISPLAY, &v));
        fflush(stdout);
    }

    /* Touch on event1 (gt9xx), buttons on event0/event2. */
    int fds[3], nfds = 0;
    const char *names[3] = {"/dev/input/event1", "/dev/input/event0", "/dev/input/event2"};
    for (int i = 0; i < 3; i++) {
        fds[i] = open(names[i], O_RDONLY | O_NONBLOCK);
        if (fds[i] >= 0) nfds = i + 1;
    }
    printf("input fds: %d %d %d\n", fds[0], fds[1], fds[2]);
    fflush(stdout);

    for (;;) {
        fd_set set;
        FD_ZERO(&set);
        int maxfd = -1;
        for (int i = 0; i < nfds; i++) {
            if (fds[i] >= 0) { FD_SET(fds[i], &set); if (fds[i] > maxfd) maxfd = fds[i]; }
        }
        if (select(maxfd + 1, &set, NULL, NULL, NULL) < 0) {
            if (errno == EINTR) continue;
            perror("select");
            break;
        }
        for (int i = 0; i < nfds; i++) {
            if (fds[i] < 0 || !FD_ISSET(fds[i], &set)) continue;
            struct input_event ev;
            while (read(fds[i], &ev, sizeof ev) == (ssize_t)sizeof ev) {
                if (ev.type == EV_SYN) continue;
                printf("ev%d type=%u code=%u value=%d\n", i, ev.type, ev.code, ev.value);
                fflush(stdout);
            }
        }
    }
    return 0;
}
