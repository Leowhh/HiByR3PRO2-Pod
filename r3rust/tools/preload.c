// Tiny LD_PRELOAD tracer for the stock hiby_player (glibc, hard-float MIPS).
// Logs open/openat paths and ioctl request numbers to a file. All real work
// goes through glibc's syscall() so no hand-written inline asm is involved.
#include <stdarg.h>

#define O_WRONLY 1
#define O_CREAT 0x100
#define O_APPEND 0x800

#define NR_WRITE 4004
#define NR_OPEN 4005
#define NR_CLOSE 4006
#define NR_IOCTL 4054
#define NR_OPENAT 4288

extern long syscall(long number, ...);

static int log_fd = -1;

static long slen(const char *s) {
    long n = 0;
    while (s && s[n]) n++;
    return n;
}

static void log_write(const char *s, long n) {
    if (log_fd >= 0 && n > 0) syscall(NR_WRITE, log_fd, (long)s, n);
}

static void log_str(const char *s) {
    log_write(s, slen(s));
}

static char *put_hex(char *p, unsigned long v) {
    static const char hx[] = "0123456789abcdef";
    char tmp[16];
    int i = 0;
    if (v == 0) tmp[i++] = '0';
    while (v) {
        tmp[i++] = hx[v & 15];
        v >>= 4;
    }
    *p++ = '0';
    *p++ = 'x';
    while (i) *p++ = tmp[--i];
    return p;
}

static char *put_dec(char *p, long v) {
    char tmp[24];
    int i = 0;
    if (v < 0) {
        *p++ = '-';
        v = -v;
    }
    if (v == 0) tmp[i++] = '0';
    while (v) {
        tmp[i++] = '0' + (v % 10);
        v /= 10;
    }
    while (i) *p++ = tmp[--i];
    return p;
}

static void open_log(void) {
    if (log_fd < 0) {
        log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                              O_WRONLY | O_CREAT | O_APPEND, 0644);
    }
}

static void log_open(const char *path) {
    open_log();
    char buf[512];
    char *p = buf;
    const char *tag = "open ";
    while (*tag) *p++ = *tag++;
    long n = slen(path);
    if (n > 400) n = 400;
    for (long i = 0; i < n; i++) *p++ = path[i];
    *p++ = '\n';
    log_write(buf, p - buf);
}

static void log_ioctl(int fd, unsigned long req, long arg, long ret) {
    open_log();
    char buf[160];
    char *p = buf;
    const char *t1 = "ioctl fd=";
    while (*t1) *p++ = *t1++;
    p = put_dec(p, fd);
    const char *t2 = " req=";
    while (*t2) *p++ = *t2++;
    p = put_hex(p, req);
    const char *t3 = " arg=";
    while (*t3) *p++ = *t3++;
    p = put_hex(p, (unsigned long)arg);
    const char *t4 = " ret=";
    while (*t4) *p++ = *t4++;
    p = put_dec(p, ret);
    *p++ = '\n';
    log_write(buf, p - buf);
}

int open(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPEN, (long)path, flags, mode);
}

int open64(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPEN, (long)path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
}

int openat64(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
}

int ioctl(int fd, unsigned long req, ...) {
    va_list ap;
    va_start(ap, req);
    long arg = va_arg(ap, long);
    va_end(ap);
    long r = syscall(NR_IOCTL, fd, (long)req, arg);
    log_ioctl(fd, req, arg, r);
    return (int)r;
}

__attribute__((constructor)) static void on_load(void) {
    log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                          O_WRONLY | O_CREAT | O_APPEND, 0644);
    log_str("preload loaded\n");
}
