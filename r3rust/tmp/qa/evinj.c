/* QA-only evdev touch injector. Writes Protocol-B MT events to goodix-ts. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <fcntl.h>
#include <linux/input.h>
#include <sys/time.h>
#include <errno.h>

static int fd;
static void ev(unsigned short type, unsigned short code, int value) {
    struct input_event e;
    memset(&e, 0, sizeof(e));
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    ((struct timeval *)(void *)&e)->tv_sec = ts.tv_sec;
    ((struct timeval *)(void *)&e)->tv_usec = ts.tv_nsec / 1000;
    e.type = type; e.code = code; e.value = value;
    if (write(fd, &e, sizeof(e)) != (ssize_t)sizeof(e)) {
        perror("write input_event");
        exit(3);
    }
}
static void syn(void) { ev(EV_SYN, SYN_REPORT, 0); }
static void pos(int x, int y) {
    ev(EV_ABS, ABS_MT_POSITION_X, x);
    ev(EV_ABS, ABS_MT_POSITION_Y, y);
}
static void down(int x, int y) {
    ev(EV_ABS, ABS_MT_TRACKING_ID, 1701);
    pos(x, y);
    ev(EV_KEY, BTN_TOUCH, 1);
    syn();
}
static void move(int x, int y) { pos(x, y); syn(); }
static void up(int x, int y) {
    pos(x, y);
    ev(EV_ABS, ABS_MT_TRACKING_ID, -1);
    ev(EV_KEY, BTN_TOUCH, 0);
    syn();
}
static unsigned long long mono_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (unsigned long long)ts.tv_sec * 1000000ULL + ts.tv_nsec / 1000ULL;
}
static int ms_value(const char *s, int def) {
    int v = atoi(s);
    return v > 0 ? v : def;
}
int main(int argc, char **argv) {
    const char *dev = "/dev/input/event1";
    int x0, y0, x1, y1, duration = 280, hold = 40, steps = 14;
    if (argc < 6) {
        fprintf(stderr, "usage: %s x0 y0 x1 y1 duration_ms [steps] [hold_ms] [device]\n", argv[0]);
        return 2;
    }
    x0=atoi(argv[1]); y0=atoi(argv[2]); x1=atoi(argv[3]); y1=atoi(argv[4]);
    duration=ms_value(argv[5], 280);
    if (argc > 6) steps=ms_value(argv[6], 14);
    if (argc > 7) hold=atoi(argv[7]) >= 0 ? atoi(argv[7]) : hold;
    if (argc > 8) dev=argv[8];
    fd = open(dev, O_WRONLY);
    if (fd < 0) { perror(dev); return 3; }
    unsigned long long down_us = mono_us();
    printf("EVINJ down %llu %d %d %d %d %d\n", down_us, x0, y0, x1, y1, duration);
    fflush(stdout);
    down(x0, y0);
    if (hold) usleep((useconds_t)hold * 1000);
    for (int i = 1; i <= steps; ++i) {
        int x = x0 + (x1 - x0) * i / steps;
        int y = y0 + (y1 - y0) * i / steps;
        move(x, y);
        if (i < steps) usleep((useconds_t)duration * 1000 / steps);
    }
    up(x1, y1);
    printf("EVINJ up %llu %llu\n", mono_us(), down_us);
    fflush(stdout);
    usleep(20000);
    close(fd);
    return 0;
}
