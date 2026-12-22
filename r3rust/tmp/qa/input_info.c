/* Read-only R3 touch capability probe. No grab, no writes, no clock changes. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <linux/input.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

static int has_bit(const unsigned char *bits, int n) {
    return !!(bits[n / 8] & (1u << (n % 8)));
}

int main(void) {
    int fd = open("/dev/input/event1", O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) { perror("event1"); return 1; }
    char name[96] = {0};
    unsigned char events[(EV_MAX + 8) / 8] = {0};
    unsigned char axes[(ABS_MAX + 8) / 8] = {0};
    int version = 0;
    if (ioctl(fd, EVIOCGNAME(sizeof(name)-1), name) < 0 ||
        ioctl(fd, EVIOCGVERSION, &version) < 0 ||
        ioctl(fd, EVIOCGBIT(0,sizeof(events)),events) < 0 ||
        ioctl(fd, EVIOCGBIT(EV_ABS,sizeof(axes)),axes) < 0) {
        perror("input capability query"); close(fd); return 2;
    }
    printf("event1 name=%s version=%x event_bytes=%zu EV_SYN=%d EV_ABS=%d EV_KEY=%d\n",
           name,version,sizeof(struct input_event),has_bit(events,EV_SYN),
           has_bit(events,EV_ABS),has_bit(events,EV_KEY));
    for (int code = 0; code <= ABS_MAX; ++code) {
        if (!has_bit(axes,code)) continue;
        struct input_absinfo a = {0};
        if (ioctl(fd,EVIOCGABS(code),&a) < 0) { perror("EVIOCGABS"); close(fd); return 3; }
        printf("abs=%02x min=%d max=%d fuzz=%d flat=%d resolution=%d\n",
               code,a.minimum,a.maximum,a.fuzz,a.flat,a.resolution);
    }
    close(fd);
    return strcmp(name,"goodix-ts") != 0 || !has_bit(axes,ABS_MT_POSITION_X)
        || !has_bit(axes,ABS_MT_POSITION_Y) || !has_bit(events,EV_SYN);
}
