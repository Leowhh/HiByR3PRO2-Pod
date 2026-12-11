#include <stdio.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <string.h>
#include <errno.h>

static long raw3(long n, long a, long b, long c) {
    register long v0 __asm__("v0") = n;
    register long a0 __asm__("a0") = a;
    register long a1 __asm__("a1") = b;
    register long a2 __asm__("a2") = c;
    __asm__ volatile("syscall" : "+r"(v0) : "r"(a0), "r"(a1), "r"(a2) : "memory");
    return v0;
}

int main(void) {
    char info[256];
    int fd = open("/dev/snd/controlC0", O_RDWR);
    printf("libc open fd=%d errno=%d\n", fd, errno);
    int r = ioctl(fd, 0x41785501, info);
    printf("libc ioctl ret=%d errno=%d\n", r, errno);
    close(fd);

    long rfd = raw3(4005, (long)"/dev/snd/controlC0", O_RDWR, 0);
    printf("raw open ret=%ld\n", rfd);
    memset(info, 0, sizeof info);
    long ri = raw3(4054, rfd, 0x41785501, (long)info);
    printf("raw ioctl ret=%ld\n", ri);
    raw3(4006, rfd, 0, 0);
    return 0;
}
