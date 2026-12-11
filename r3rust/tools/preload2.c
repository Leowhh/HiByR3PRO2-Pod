// Raw syscall / libc tracer for the stock hiby_player (glibc, hard-float MIPS).
// Logs open/openat/fopen paths, every ioctl, and decodes the payload of the
// ALSA ioctls the player issues directly on /dev/snd/* (it does not use
// libasound symbols) plus /dev/sa-config commands. Built -nostdlib; the real
// work goes through glibc syscall()/dlsym().
#include <stdarg.h>

#define O_WRONLY 1
#define O_CREAT 0x100
#define O_APPEND 0x800

#define NR_WRITE 4004
#define NR_OPEN 4005
#define NR_IOCTL 4054
#define NR_OPENAT 4288

#define RTLD_NEXT ((void *)-1L)

extern long syscall(long number, ...);
extern void *dlsym(void *handle, const char *symbol);

static int log_fd = -1;
static char fdclass[256];

static long slen(const char *s) {
    long n = 0;
    while (s && s[n]) n++;
    return n;
}

static int endswith(const char *s, const char *suf) {
    long a = slen(s), b = slen(suf);
    if (b > a) return 0;
    for (long i = 0; i < b; i++)
        if (s[a - b + i] != suf[i]) return 0;
    return 1;
}

static void log_write(const char *s, long n) {
    if (log_fd >= 0 && n > 0) syscall(NR_WRITE, log_fd, (long)s, n);
}

static char *put_str(char *p, const char *s) {
    long n = slen(s);
    if (n > 220) n = 220;
    for (long i = 0; i < n; i++) *p++ = s[i];
    return p;
}

static char *put_hex(char *p, unsigned long v) {
    static const char hx[] = "0123456789abcdef";
    char tmp[16];
    int i = 0;
    *p++ = '0';
    *p++ = 'x';
    if (v == 0) tmp[i++] = '0';
    while (v) {
        tmp[i++] = hx[v & 15];
        v >>= 4;
    }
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

static void log_line(char *buf, char *p) {
    *p++ = '\n';
    log_write(buf, p - buf);
}

static void alog2(const char *name, long v) {
    char buf[320];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_dec(p, v);
    log_line(buf, p);
}

static void alog_str(const char *name, const char *s) {
    char buf[512];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_str(p, s);
    log_line(buf, p);
}

static void open_log(void) {
    if (log_fd < 0) {
        log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                              O_WRONLY | O_CREAT | O_APPEND, 0644);
    }
}

static char classify(const char *path) {
    if (!path) return 0;
    if (endswith(path, "/dev/snd/pcmC0D0p")) return 'P';
    if (endswith(path, "/dev/snd/controlC0")) return 'C';
    if (endswith(path, "sa-config")) return 'S';
    if (endswith(path, "/dev/fb0")) return 'F';
    return 0;
}

static void note_fd(int fd, char cls) {
    if (fd >= 0 && fd < 256 && cls) fdclass[fd] = cls;
}

static void log_open(const char *path, int fd) {
    open_log();
    note_fd(fd, classify(path));
    char buf[512];
    char *p = buf;
    const char *tag = "open ";
    while (*tag) *p++ = *tag++;
    p = put_str(p, path);
    log_line(buf, p);
}

static void log_ioctl(int fd, unsigned long req, long arg, long ret) {
    open_log();
    char buf[240];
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
    log_line(buf, p);
}

// ---------- payload decoding ----------

// struct snd_pcm_hw_params (userspace, 0x25c bytes as used by this ALSA)
// flags(0) masks[3]@4 mres[5]@100 intervals[12]@260 ires[9]@404
// rmask 512 cmask 516 info 520 msbits 524 rate_num 528 rate_den 532
// fifo_size 536 reserved 64 -> 604
#define HP_CHANNELS 284
#define HP_RATE 296
#define HP_BITS 260
#define HP_PERIOD 320
#define HP_BUFFER 368
#define HP_INFO 520
#define HP_MSBITS 524
#define HP_FIFO 536

static unsigned rd32(long base, int off) {
    return *(volatile unsigned int *)(base + off);
}

static void dump_hw_params(long arg, unsigned long size) {
    if (arg < 0x1000 || size < 0x25c) return;
    char buf[512];
    char *p = put_str(buf, "  hp bits=");
    p = put_dec(p, (long)rd32(arg, HP_BITS));
    *p++ = ',';
    p = put_dec(p, (long)rd32(arg, HP_BITS + 4));
    p = put_str(p, " ch=");
    p = put_dec(p, (long)rd32(arg, HP_CHANNELS));
    *p++ = ',';
    p = put_dec(p, (long)rd32(arg, HP_CHANNELS + 4));
    p = put_str(p, " rate=");
    p = put_dec(p, (long)rd32(arg, HP_RATE));
    *p++ = ',';
    p = put_dec(p, (long)rd32(arg, HP_RATE + 4));
    log_line(buf, p);

    p = put_str(buf, "  hp period=");
    p = put_dec(p, (long)rd32(arg, HP_PERIOD));
    *p++ = ',';
    p = put_dec(p, (long)rd32(arg, HP_PERIOD + 4));
    p = put_str(p, " buffer=");
    p = put_dec(p, (long)rd32(arg, HP_BUFFER));
    *p++ = ',';
    p = put_dec(p, (long)rd32(arg, HP_BUFFER + 4));
    p = put_str(p, " fifo=");
    p = put_dec(p, (long)rd32(arg, HP_FIFO));
    p = put_str(p, " info=");
    p = put_hex(p, rd32(arg, HP_INFO));
    p = put_str(p, " msbits=");
    p = put_dec(p, (long)rd32(arg, HP_MSBITS));
    log_line(buf, p);

    // access mask (mask 0) and format mask (mask 1) bitmaps
    p = put_str(buf, "  hp access=");
    p = put_hex(p, rd32(arg, 4));
    p = put_str(p, " format=");
    p = put_hex(p, rd32(arg, 36));
    p = put_str(p, " rmask=");
    p = put_hex(p, rd32(arg, 512));
    p = put_str(p, " cmask=");
    p = put_hex(p, rd32(arg, 516));
    log_line(buf, p);
}

static void dump_sw_params(long arg, unsigned long size) {
    if (arg < 0x1000 || size < 0x24) return;
    char buf[400];
    char *p = put_str(buf, "  sw tstamp=");
    p = put_dec(p, (long)rd32(arg, 0));
    p = put_str(p, " step=");
    p = put_dec(p, (long)rd32(arg, 4));
    p = put_str(p, " sleep_min=");
    p = put_dec(p, (long)rd32(arg, 8));
    p = put_str(p, " avail_min=");
    p = put_dec(p, (long)rd32(arg, 12));
    log_line(buf, p);
    p = put_str(buf, "  sw xfer_align=");
    p = put_dec(p, (long)rd32(arg, 16));
    p = put_str(p, " start_thr=");
    p = put_dec(p, (long)rd32(arg, 20));
    p = put_str(p, " stop_thr=");
    p = put_dec(p, (long)rd32(arg, 24));
    p = put_str(p, " silence_thr=");
    p = put_dec(p, (long)rd32(arg, 28));
    p = put_str(p, " silence=");
    p = put_dec(p, (long)rd32(arg, 32));
    log_line(buf, p);
}

static int xfer_count = 0;

static void dump_xfer(long arg, unsigned long size, int nr) {
    if (arg < 0x1000 || size < 12) return;
    xfer_count++;
    if (xfer_count > 4 && (xfer_count % 500) != 0) return;
    char buf[300];
    char *p = put_str(buf, nr == 0x51 ? "  xfer(read) " : "  xfer(write) ");
    p = put_dec(p, xfer_count);
    p = put_str(p, " result=");
    p = put_dec(p, (long)rd32(arg, 0));
    p = put_str(p, " buf=");
    p = put_hex(p, rd32(arg, 4));
    p = put_str(p, " frames=");
    p = put_dec(p, (long)rd32(arg, 8));
    log_line(buf, p);
}

static void dump_ctl_value(long arg, unsigned long size) {
    if (arg < 0x1000 || size < 76) return;
    char buf[480];
    char *p = put_str(buf, "  ctl numid=");
    p = put_dec(p, (long)rd32(arg, 0));
    p = put_str(p, " iface=");
    p = put_dec(p, (long)rd32(arg, 4));
    p = put_str(p, " name=");
    // name[44] at offset 16, NUL-terminated within the array
    char *s = (char *)(arg + 16);
    for (int i = 0; i < 44 && s[i]; i++) *p++ = s[i];
    log_line(buf, p);
    // struct snd_ctl_elem_value: id(64) indirect(4) union@68 -> integer.idx@68,
    // integer.value[]@72, then reserved[128] (total 712 = 0x2c8).
    p = put_str(buf, "  ctl idx=");
    p = put_dec(p, (long)rd32(arg, 68));
    p = put_str(p, " value=");
    p = put_dec(p, (long)rd32(arg, 72));
    for (int i = 1; i < 4; i++) {
        if ((unsigned long)(72 + i * 4 + 4) > size) break;
        *p++ = ',';
        p = put_dec(p, (long)rd32(arg, 72 + i * 4));
    }
    log_line(buf, p);
}

static void dump_generic(long arg, unsigned long size) {
    if (arg < 0x1000 || arg > 0x7effffffUL || size < 4) return;
    char buf[300];
    char *p = put_str(buf, "  words=");
    int n = (int)(size / 4);
    if (n > 8) n = 8;
    for (int i = 0; i < n; i++) {
        if (i) *p++ = ',';
        p = put_hex(p, rd32(arg, i * 4));
    }
    log_line(buf, p);
}

static void decode_ioctl(int fd, unsigned long req, long arg, long ret) {
    char cls = (fd >= 0 && fd < 256) ? fdclass[fd] : 0;
    unsigned nr = req & 0xff;
    unsigned type = (req >> 8) & 0xff;
    unsigned long size = (req >> 16) & 0x3fff;
    if (cls == 'P' && type == 0x41) {
        if (nr == 0x10 || nr == 0x11) dump_hw_params(arg, size);
        else if (nr == 0x13) dump_sw_params(arg, size);
        else if (nr == 0x50 || nr == 0x51 || nr == 0x52) dump_xfer(arg, size, (int)nr);
    } else if (cls == 'C' && type == 0x55 && nr == 0x13) {
        dump_ctl_value(arg, size);
    } else if (cls == 'S') {
        dump_generic(arg, size ? size : 32);
    }
}

// ---------- raw syscall wrappers ----------

int open(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    int fd = (int)syscall(NR_OPEN, (long)path, flags, mode);
    log_open(path, fd);
    return fd;
}

int open64(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    int fd = (int)syscall(NR_OPEN, (long)path, flags, mode);
    log_open(path, fd);
    return fd;
}

int openat(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    int fd;
    {
        extern long syscall(long, ...);
        fd = (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
    }
    log_open(path, fd);
    return fd;
}

int openat64(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    int fd;
    {
        extern long syscall(long, ...);
        fd = (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
    }
    log_open(path, fd);
    return fd;
}

int ioctl(int fd, unsigned long req, ...) {
    va_list ap;
    va_start(ap, req);
    long arg = va_arg(ap, long);
    va_end(ap);
    long r = syscall(NR_IOCTL, fd, (long)req, arg);
    log_ioctl(fd, req, arg, r);
    decode_ioctl(fd, req, arg, r);
    return (int)r;
}

// glibc's fopen uses hidden aliases internally, so the player's music files
// are only visible if its own calls go through the exported symbol.
typedef void *(*fn_fopen_t)(const char *, const char *);
static fn_fopen_t real_fopen, real_fopen64;

void *fopen(const char *path, const char *mode) {
    if (!real_fopen) real_fopen = (fn_fopen_t)dlsym(RTLD_NEXT, "fopen");
    void *f = real_fopen ? real_fopen(path, mode) : 0;
    log_open(path, -1);
    return f;
}

void *fopen64(const char *path, const char *mode) {
    if (!real_fopen64) real_fopen64 = (fn_fopen_t)dlsym(RTLD_NEXT, "fopen64");
    void *f = real_fopen64 ? real_fopen64(path, mode) : 0;
    log_open(path, -1);
    return f;
}

__attribute__((constructor)) static void on_load(void) {
    log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                          O_WRONLY | O_CREAT | O_APPEND, 0644);
    char buf[64];
    char *p = buf;
    const char *t = "preload v2 loaded\n";
    while (*t) *p++ = *t++;
    log_write(buf, p - buf);
}
